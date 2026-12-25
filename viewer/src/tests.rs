//! App tests: the whole viewer driven through Rune's headless `Runtime` (pointer, keys,
//! wheel), checked through its state, the copied text and where pages are drawn.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use super::*;
use crate::layout::{GAP, PAD};
use crate::navigation::MAX_ZOOM;
use crate::opener::{OpenFailure, Opener, Report};
use crate::position::Position;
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
mod delete;
mod edits;
mod empty_fields;
mod form_fill;
mod form_scripts;
mod form_validate;
mod form_view;
mod insert;
mod mark_control;
mod marks;
mod opening;
mod pages;
mod password;
mod placing;
mod print;
mod read_only;
mod reorder;
mod repair;
mod save;
mod scroll_bar;
pub(crate) mod settings;
mod sidebar_switcher;
mod sign;
mod signature_bar;
mod signature_on_page;
mod signatures;
mod toolbar_overflow;
mod trust_signer;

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

/// The open document's form view (it shows in one).
fn form_view(rt: &Runtime<State>) -> &crate::form::FormView {
    rt.state.doc.as_ref().unwrap().form().expect("in the form view")
}

fn settle(rt: &mut Runtime<State>) {
    for _ in 0..120 {
        rt.frame(1.0 / 60.0);
    }
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key}")).rect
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

#[test]
fn opens_at_fit_width_and_renders_the_visible_pages() {
    let rt = app();
    let s = &rt.state;
    // The widest page (the landscape page 3) fills the width; the others are centered.
    let wide = rect(&rt, "page2");
    let v = rect(&rt, "viewport");
    assert!((wide[2] - (v[2] - 2.0 * PAD)).abs() < 2.0, "fit width: page {wide:?} in {v:?}");
    let narrow = rect(&rt, "page0");
    assert!((narrow[0] + narrow[2] / 2.0 - (v[0] + v[2] / 2.0)).abs() < 1.0, "centered: {narrow:?} in {v:?}");
    let slot = &s.doc.as_ref().unwrap().pages[0];
    assert!((slot.rendered_scale() - s.zoom * 2.0).abs() < 0.05, "sharp at 2x: {}", slot.rendered_scale());
    assert!(slot.text.is_some(), "text layer ready");
}

#[test]
fn dragging_selects_and_ctrl_c_copies() {
    let mut rt = app();
    // From "This" to the end of "them." three lines down.
    let (first, n) = find(
        &rt,
        0,
        "This is the first column of the test document. It wraps over several lines so that a drag can select across them.",
    );
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    let (x1, y1) = over_glyph(&rt, 0, first + n - 1, 0.9);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.pointer_move((x0 + x1) / 2.0, y1);
    rt.pointer_move(x1, y1);
    rt.pointer_up(x1, y1);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        copied(&mut rt),
        "This is the first column of the test\ndocument. It wraps over several lines so\nthat a drag can select across them."
    );
}

#[test]
fn double_click_selects_a_word() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "template");
    let (x, y) = over_glyph(&rt, 0, first + 2, 0.5);
    for _ in 0..2 {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
    }
    rt.frame(1.0 / 60.0);
    assert_eq!(copied(&mut rt), "template");
}

#[test]
fn select_all_copies_every_page_in_reading_order() {
    let mut rt = app();
    rt.key(KeyEvent { key: Key::Command('a'), mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
    rt.frame(1.0 / 60.0);
    let all = copied(&mut rt);
    let at = |needle: &str| all.find(needle).unwrap_or_else(|| panic!("{needle:?} in {all:?}"));
    let order = [
        at("Viewer Test Document"),
        at("The left column ends with this line."),
        at("The second column starts here"),
        at("2 Second Page"),
        at("3 Conclusions"),
    ];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "columns, then pages, in order: {order:?}");
    assert!(all.trim_end().ends_with("9813083220"), "ends with the last reference: {:?}", &all[all.len() - 80..]);
}

#[test]
fn ctrl_plus_zooms_in_and_rerenders_sharp() {
    let mut rt = app();
    let before = rt.state.zoom;
    rt.key(KeyEvent { key: Key::Command('='), mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let s = &rt.state;
    assert!(s.zoom > before && s.fit.is_none(), "{before} -> {}", s.zoom);
    let slot = &s.doc.as_ref().unwrap().pages[s.per_doc.page];
    assert!(
        (slot.rendered_scale() - s.zoom * 2.0).abs() / (s.zoom * 2.0) < 0.15,
        "re-rendered: {} vs {}",
        slot.rendered_scale(),
        s.zoom * 2.0
    );
}

fn ctrl_wheel(rt: &mut Runtime<State>, x: f32, y: f32, dy: f32) {
    let ctrl = Mods { ctrl: true, cmd: true, ..Mods::default() };
    rt.wheel_event(WheelEvent::new(0.0, dy).at(x, y).mods(ctrl));
}

#[test]
fn ctrl_wheel_zooms_about_the_pointer_without_moving_the_page() {
    let mut rt = app();
    // Scroll down a bit first, so the anchor isn't at the top edge.
    let v = rect(&rt, "viewport");
    rt.wheel_event(WheelEvent::new(0.0, -100.0).at(v[0] + 300.0, v[1] + 300.0));
    settle(&mut rt);
    let (first, _) = find(&rt, 0, "template");
    let (x, y) = over_glyph(&rt, 0, first, 0.0);
    let before = rt.state.zoom;

    // Three notches up in one frame, as a fast wheel delivers them.
    for _ in 0..3 {
        ctrl_wheel(&mut rt, x, y, 120.0);
    }
    settle(&mut rt);
    let zoomed = rt.state.zoom;
    assert!(zoomed > before * 1.6 && zoomed < before * 1.9, "wheel up zooms in ~1.2x a notch: {before} -> {zoomed}");
    let (x2, y2) = over_glyph(&rt, 0, first, 0.0);
    assert!(
        (x2 - x).abs() < 1.5 && (y2 - y).abs() < 1.5,
        "the word stays under the pointer: ({x}, {y}) -> ({x2}, {y2})"
    );

    // And back down, one notch per frame.
    for _ in 0..3 {
        ctrl_wheel(&mut rt, x, y, -120.0);
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    assert!((rt.state.zoom - before).abs() < 0.01, "back to {before}: {}", rt.state.zoom);
    let (x3, y3) = over_glyph(&rt, 0, first, 0.0);
    assert!((x3 - x).abs() < 1.5 && (y3 - y).abs() < 1.5, "still under the pointer: ({x}, {y}) -> ({x3}, {y3})");
}

#[test]
fn a_plain_wheel_still_scrolls() {
    let mut rt = app();
    let (v, zoom) = (rect(&rt, "viewport"), rt.state.zoom);
    rt.wheel_event(WheelEvent::new(0.0, -200.0).at(v[0] + 300.0, v[1] + 300.0));
    settle(&mut rt);
    assert!(rt.state.scroll.get()[1] > 100.0, "scrolled: {:?}", rt.state.scroll.get());
    assert_eq!(rt.state.zoom, zoom, "no zoom");
}

/// Where page `i` is drawn, as of the last frame.
fn drawn(rt: &Runtime<State>, i: usize) -> [f32; 4] {
    rt.presented(&format!("page{i}")).expect("page drawn").0
}

#[test]
fn zooming_lands_at_once_instead_of_jumping_and_gliding_back() {
    let mut rt = app();
    let v = rect(&rt, "viewport");
    rt.wheel_event(WheelEvent::new(0.0, -300.0).at(v[0] + 300.0, v[1] + 300.0));
    settle(&mut rt);
    let (x, y) = (v[0] + 300.0, v[1] + 300.0);
    for (dy, steps) in [(120.0, 2), (-120.0, 3), (120.0, 1)] {
        for _ in 0..steps {
            ctrl_wheel(&mut rt, x, y, dy);
        }
        rt.frame(1.0 / 60.0);
        let first = drawn(&rt, 0);
        settle(&mut rt);
        let last = drawn(&rt, 0);
        let moved = first.iter().zip(&last).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(moved < 0.5, "the first frame after the zoom already shows the final layout: {first:?} then {last:?}");
    }
}

#[test]
fn double_and_triple_click_on_the_right_half_of_the_last_letter() {
    let mut rt = app();
    let (first, n) = find(&rt, 0, "template");
    let at = over_glyph(&rt, 0, first + n - 1, 0.9);
    click(&mut rt, at, 2);
    assert_eq!(copied(&mut rt), "template", "double click on the right of the final 'e'");

    let (first, n) = find(&rt, 0, "that a drag can select across them.");
    rt.frame(1.0); // a new click run
    let at = over_glyph(&rt, 0, first + n - 1, 0.9);
    click(&mut rt, at, 3);
    assert_eq!(copied(&mut rt), "that a drag can select across them.", "triple click at the line's end");
}

#[test]
fn copy_skips_a_page_whose_text_failed_instead_of_extracting_it_again() {
    let mut rt = app();
    {
        let page = &mut rt.state.doc.as_mut().unwrap().pages[1];
        page.text = None;
        page.text_failed = true;
    }
    command(&mut rt, 'a');
    rt.frame(1.0 / 60.0);
    let all = copied(&mut rt);
    assert!(all.contains("Viewer Test Document") && all.contains("3 Conclusions"), "{all:?}");
    assert!(!all.contains("Second Page"), "the failed page is skipped: {all:?}");
    assert!(rt.state.doc.as_ref().unwrap().pages[1].text.is_none(), "and not extracted again");
}

#[test]
fn next_page_twice_in_a_row_moves_two_pages() {
    let mut rt = app();
    key(&mut rt, Key::Right);
    rt.frame(1.0 / 60.0);
    key(&mut rt, Key::Right);
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.page, 2);
    // The last page is short, so the view stops at the end with it in the upper part.
    let top = drawn(&rt, 2)[1];
    let v = rect(&rt, "viewport");
    assert!(top >= v[1] && top < v[1] + v[3] / 3.0, "page 3 shows at the top: {top} in {v:?}");
}

#[test]
fn a_zoom_during_a_render_rerenders_once_that_render_finishes() {
    let mut rt = app();
    let page = rt.state.per_doc.page;
    rt.state.workers.as_ref().unwrap().start_render_for_test(page);
    // Two steps (121% -> 150%): enough change to need a sharper render.
    command(&mut rt, '=');
    command(&mut rt, '=');
    settle(&mut rt);
    let want = rt.state.zoom * 2.0;
    let have = |rt: &Runtime<State>| rt.state.doc.as_ref().unwrap().pages[page].rendered_scale();
    assert!((have(&rt) - want).abs() / want > 0.15, "still busy with the old render");
    rt.state.workers.as_ref().unwrap().finish_render_for_test(page);
    settle(&mut rt);
    assert!((have(&rt) - want).abs() / want < 0.15, "sharp after it finished: {} vs {want}", have(&rt));
}

#[test]
fn far_pages_release_their_text_unless_a_copy_waits_for_it() {
    let mut rt = app();
    // Shrink the view so that only page 1 counts as near.
    rt.state.viewport = [WINDOW.0, 200.0];
    rt.state.doc.as_mut().unwrap().pages.iter_mut().for_each(|p| p.text = None);
    command(&mut rt, 'a');
    rt.frame(1.0 / 60.0);
    let all = copied(&mut rt);
    assert!(all.ends_with("9813083220"), "the copy waited for every page: {all:?}");
}

/// Toolbar button `key` as assistive technology reads it: its name and whether it's pressed.
fn tool_button(rt: &Runtime<State>, key: &str) -> Option<(String, bool)> {
    let tree = rt.accessibility_tree();
    let (_, n) = tree.nodes.iter().find(|(_, n)| n.author_id() == Some(key))?;
    Some((n.label().unwrap_or_default().to_string(), n.toggled() == Some(rune::accesskit::Toggled::True)))
}

/// Which tool's button the toolbar shows pressed.
fn pressed_tool(rt: &Runtime<State>) -> &'static str {
    let hand = tool_button(rt, "hand").expect("hand tool button").1;
    let select = tool_button(rt, "select").expect("select tool button").1;
    match (hand, select) {
        (true, false) => "hand",
        (false, true) => "select",
        other => panic!("exactly one tool button pressed: (hand, select) = {other:?}"),
    }
}

#[test]
fn the_viewer_starts_with_the_select_tool() {
    let rt = app();
    assert_eq!(pressed_tool(&rt), "select");
    assert_eq!(tool_button(&rt, "hand").unwrap().0, "Hand tool (H)");
    assert_eq!(tool_button(&rt, "select").unwrap().0, "Select tool (V)");
}

#[test]
fn glyph_buttons_and_pages_have_names_a_screen_reader_can_say() {
    let rt = app();
    let tree = rt.accessibility_tree();
    let name = |key: &str| {
        let (_, n) =
            tree.nodes.iter().find(|(_, n)| n.author_id() == Some(key)).unwrap_or_else(|| panic!("{key} in the tree"));
        n.label().unwrap_or_default().to_string()
    };
    assert_eq!(name("prev"), "Previous page");
    assert_eq!(name("next"), "Next page");
    assert_eq!(name("zoomout"), "Zoom out");
    assert_eq!(name("zoomin"), "Zoom in");
    assert_eq!(name("page0"), "Page 1");
    // The glyph a button draws isn't read out as a label of its own.
    let glyphs: Vec<_> =
        tree.nodes.iter().filter_map(|(_, n)| n.label()).filter(|l| ["‹", "›", "−", "+"].contains(&&**l)).collect();
    assert!(glyphs.is_empty(), "glyphs in the tree: {glyphs:?}");
}

/// Clicks the middle of the element `key` where it's drawn.
fn click_on(rt: &mut Runtime<State>, key: &str) {
    let [x, y, w, h] = rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
    click(rt, (x + w / 2.0, y + h / 2.0), 1);
}

#[test]
fn the_toolbar_buttons_choose_the_tool() {
    let mut rt = app();
    click_on(&mut rt, "hand");
    assert_eq!(pressed_tool(&rt), "hand");
    click_on(&mut rt, "select");
    assert_eq!(pressed_tool(&rt), "select");
}

#[test]
fn the_tool_buttons_have_tooltips_naming_the_tool_and_its_key() {
    let mut rt = app();
    for (key, tip) in [("hand", "Hand tool (H)"), ("select", "Select tool (V)")] {
        let [x, y, w, h] = rt.presented(key).expect("drawn").0;
        rt.pointer_move(x + w / 2.0, y + h / 2.0);
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.help_tooltip().map(|(text, _)| text), Some(tip), "resting on {key}");
    }
}

fn type_key(rt: &mut Runtime<State>, text: &str, mods: Mods) {
    rt.key(KeyEvent { key: Key::Text(text.into()), mods });
    rt.frame(1.0 / 60.0);
}

#[test]
fn h_and_v_choose_the_tool() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    assert_eq!(pressed_tool(&rt), "hand");
    type_key(&mut rt, "v", Mods::default());
    assert_eq!(pressed_tool(&rt), "select");
}

#[test]
fn h_and_v_with_a_modifier_leave_the_tool_alone() {
    let mut rt = app();
    type_key(&mut rt, "H", Mods { shift: true, ..Mods::default() });
    type_key(&mut rt, "h", Mods { alt: true, ..Mods::default() });
    assert_eq!(pressed_tool(&rt), "select");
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

/// The empty window shows the logo at 305 × 90 pt (its PNG is 610 × 180 px, crisp at 2×), centered
/// above "No document open" and the hint, with an error line below them; in both themes.
#[test]
fn the_empty_window_shows_the_logo_above_the_two_lines() {
    for system_dark in [false, true] {
        let mut s = new_state(true);
        s.error = Some("Couldn't open x.pdf".into());
        let mut rt = Runtime::new(s, view, WINDOW, Env { system_dark, scale: 2.0 });
        rt.poll = Some(poll);
        setup(&mut rt.state, Arc::new(|| {}));
        settle(&mut rt);
        let drawn = |key: &str| rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
        let [x, y, w, h] = drawn("logo");
        assert_eq!([w, h], [305.0, 90.0], "dark {system_dark}");
        assert!((x + w / 2.0 - WINDOW.0 / 2.0).abs() < 0.5, "centered: {x}");
        let logo = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("logo")).unwrap();
        assert_eq!((logo.role, logo.label.as_deref()), ("img", Some("Pagurus PDF")));
        let below = |a: [f32; 4], b: [f32; 4]| a[1] + a[3] <= b[1];
        let (title, hint, error) = (drawn("empty-title"), drawn("empty-hint"), drawn("error"));
        assert!(below([x, y, w, h], title) && below(title, hint) && below(hint, error));
    }
}

/// The logo drawn is the theme's (dark wordmark on light, light on dark), and follows a switch
/// of the system's theme while the window is open.
#[test]
fn the_empty_window_logo_follows_the_theme() {
    let mut rt = Runtime::new(new_state(true), view, WINDOW, Env { system_dark: false, scale: 2.0 });
    setup(&mut rt.state, Arc::new(|| {}));
    settle(&mut rt);
    // Rune's atlas holds a slot for each image a frame has drawn.
    let (light, dark) = (crate::view::logo_pixels(false), crate::view::logo_pixels(true));
    assert!(rt.images.has_slot(light, 0) && !rt.images.has_slot(dark, 0), "the light theme's logo drawn");
    rt.set_system_dark(true);
    settle(&mut rt);
    assert!(rt.images.has_slot(dark, 0), "the dark theme's logo drawn");
}

/// Drops the test document onto the window, as from a file manager.
fn drop_sample(rt: &mut Runtime<State>) {
    // Right of the middle: a sidebar wide enough for its tabs reaches past it.
    rt.drop_files(vec![SAMPLE.into()], Some((WINDOW.0 * 0.75, WINDOW.1 / 2.0)));
    settle(rt);
    assert!(rt.state.doc.is_some(), "opened: {:?}", rt.state.error);
}

#[test]
fn without_a_document_there_are_no_tool_buttons_and_h_does_nothing() {
    let mut rt = empty_app();
    assert!(tool_button(&rt, "hand").is_none() && tool_button(&rt, "select").is_none());
    type_key(&mut rt, "h", Mods::default());
    drop_sample(&mut rt);
    assert_eq!(pressed_tool(&rt), "select");
}

#[test]
fn the_tool_stays_when_another_document_is_opened() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    drop_sample(&mut rt);
    assert_eq!(pressed_tool(&rt), "hand");
}

#[test]
fn with_the_hand_tool_a_drag_on_a_page_keeps_the_selection() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "template");
    let word = over_glyph(&rt, 0, first + 2, 0.5);
    click(&mut rt, word, 2);
    type_key(&mut rt, "h", Mods::default());
    assert_eq!(copied(&mut rt), "template", "switching tools keeps the selection");

    let (first, n) = find(&rt, 0, "This is the first column of the test document.");
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    let (x1, y1) = over_glyph(&rt, 0, first + n - 1, 0.9);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.pointer_move(x1, y1);
    rt.pointer_up(x1, y1);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0); // a new click run
    click(&mut rt, (x0, y0), 1);
    assert_eq!(copied(&mut rt), "template", "neither the drag nor the click selected");

    type_key(&mut rt, "v", Mods::default());
    assert_eq!(copied(&mut rt), "template", "and switching back keeps it too");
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

#[test]
fn a_hand_drag_moves_the_pages_with_the_pointer() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let before = drawn(&rt, 0);
    let (x, y) = (v[0] + v[2] / 2.0, v[1] + v[3] - 100.0);
    drag(&mut rt, (x, y), &[(x, y - 50.0), (x, y - 230.0)]);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 230.0)).abs() < 0.5, "page moved up with the pointer: {before:?} -> {after:?}");
    assert_eq!(after[0], before[0], "and not sideways");
}

#[test]
fn the_hand_tool_shows_an_open_hand_and_a_closed_one_while_panning() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    let page = drawn(&rt, 0);
    let on_page = (page[0] + page[2] / 2.0, page[1] + page[3] / 2.0);
    let on_gray = (page[0] - 30.0, on_page.1);
    for (x, y) in [on_page, on_gray] {
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.cursor(), Cursor::Grab, "over ({x}, {y})");
    }
    let (x, y) = on_page;
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x, y - 40.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Grabbing, "while panning");
    rt.pointer_up(x, y - 40.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Grab, "after the pan");
}

#[test]
fn with_the_hand_tool_double_and_triple_clicks_keep_the_selection() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "template");
    let word = over_glyph(&rt, 0, first + 2, 0.5);
    click(&mut rt, word, 2);
    type_key(&mut rt, "h", Mods::default());
    let (first, _) = find(&rt, 0, "that a drag can select across them.");
    let other = over_glyph(&rt, 0, first + 2, 0.5);
    for times in [2, 3] {
        rt.frame(1.0); // a new click run
        click(&mut rt, other, times);
        assert_eq!(copied(&mut rt), "template", "after {times} clicks");
    }
}

#[test]
fn with_the_hand_tool_ctrl_a_ctrl_c_and_esc_work() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    command(&mut rt, 'a');
    rt.frame(1.0 / 60.0);
    let all = copied(&mut rt);
    assert!(all.starts_with("Viewer Test Document") && all.trim_end().ends_with("9813083220"), "{all:?}");
    key(&mut rt, Key::Escape);
    rt.frame(1.0 / 60.0);
    assert_eq!(copied(&mut rt), "", "Esc cleared the selection");
}

#[test]
fn a_drag_keeps_the_tool_it_started_with() {
    let mut rt = app();
    // A pan that sees V mid-drag keeps panning and selects nothing.
    type_key(&mut rt, "h", Mods::default());
    let before = drawn(&rt, 0);
    let (first, n) = find(&rt, 0, "This is the first column of the test document.");
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    let (x1, _) = over_glyph(&rt, 0, first + n - 1, 0.9);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.frame(1.0 / 60.0);
    type_key(&mut rt, "v", Mods::default());
    rt.pointer_move(x0, y0 - 100.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x1, y0 - 100.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x1, y0 - 100.0);
    rt.frame(1.0 / 60.0);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 100.0)).abs() < 0.5, "kept panning: {before:?} -> {after:?}");
    assert_eq!(copied(&mut rt), "", "and selected nothing");

    // A select drag that sees H mid-drag keeps selecting.
    rt.frame(1.0); // a new click run
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    let (x1, y1) = over_glyph(&rt, 0, first + n - 1, 0.9);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.frame(1.0 / 60.0);
    type_key(&mut rt, "h", Mods::default());
    rt.pointer_move(x1, y1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Text, "the I-beam until the release");
    rt.pointer_up(x1, y1);
    rt.frame(1.0 / 60.0);
    assert_eq!(copied(&mut rt), "This is the first column of the test\ndocument.");
}

#[test]
fn with_the_hand_tool_the_open_hand_shows_below_a_document_shorter_than_the_view() {
    let mut rt = app();
    for _ in 0..10 {
        command(&mut rt, '-');
    }
    settle(&mut rt);
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let doc = rt.presented("doc").expect("doc drawn").0;
    let last = drawn(&rt, rt.state.doc.as_ref().unwrap().pages.len() - 1);
    assert!(last[1] + last[3] + PAD < v[1] + v[3] - 40.0, "the pages end above the view's bottom: {last:?} in {v:?}");
    let below = (v[0] + v[2] / 2.0, v[1] + v[3] - 20.0);
    assert_eq!(cursor_at(&mut rt, below), Cursor::Grab, "below the pages ({doc:?} in {v:?})");
}

#[test]
fn a_hand_drag_on_the_gray_background_pans_too() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    let before = drawn(&rt, 0);
    // Left of the first page, which is narrower than the widest one.
    let (x, y) = (before[0] - 30.0, before[1] + before[3] / 2.0);
    drag(&mut rt, (x, y), &[(x, y - 120.0)]);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 120.0)).abs() < 0.5, "{before:?} -> {after:?}");
}

#[test]
fn a_hand_drag_pans_sideways_and_stops_at_the_documents_edges() {
    let mut rt = app();
    for _ in 0..3 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    let doc = |rt: &Runtime<State>| rt.presented("doc").expect("doc drawn").0;

    let before = doc(&rt);
    drag(&mut rt, mid, &[(mid.0 + 40.0, mid.1 + 30.0)]);
    let after = doc(&rt);
    assert!(
        (after[0] - before[0] - 40.0).abs() < 0.5 && (after[1] - before[1] - 30.0).abs() < 0.5,
        "{before:?} -> {after:?}"
    );

    drag(&mut rt, mid, &[(mid.0 + 5000.0, mid.1 + 5000.0)]);
    let start = doc(&rt);
    assert!(
        (start[0] - v[0]).abs() < 0.5 && (start[1] - v[1]).abs() < 0.5,
        "stops at the top left: {start:?} in {v:?}"
    );
    // Pushing on against the edge doesn't store up travel: dragging back moves at once.
    drag(&mut rt, mid, &[(mid.0 + 100.0, mid.1 + 100.0)]);
    drag(&mut rt, mid, &[(mid.0 - 40.0, mid.1 - 30.0)]);
    let back = doc(&rt);
    assert!(
        (back[0] - start[0] + 40.0).abs() < 0.5 && (back[1] - start[1] + 30.0).abs() < 0.5,
        "{start:?} -> {back:?}"
    );

    drag(&mut rt, mid, &[(mid.0 - 50000.0, mid.1 - 50000.0)]);
    let end = doc(&rt);
    let (right, bottom) = (end[0] + end[2], end[1] + end[3]);
    assert!(
        (right - (v[0] + v[2])).abs() < 0.5 && (bottom - (v[1] + v[3])).abs() < 0.5,
        "stops at the bottom right: {end:?} in {v:?}"
    );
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

#[test]
fn with_the_select_tool_the_i_beam_shows_over_words_and_the_gaps_between_them() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "first column");
    let word = over_glyph(&rt, 0, first + 1, 0.5);
    assert_eq!(cursor_at(&mut rt, word), Cursor::Text, "over \"first\"");
    // Between the "t" of "first" and the "c" of "column".
    let (x0, y) = over_glyph(&rt, 0, first + 4, 1.0);
    let (x1, _) = over_glyph(&rt, 0, first + 5, 0.0);
    assert!(x1 - x0 > 1.0, "a gap to point at: {x0} .. {x1}");
    let margin = over_page(&rt, 0, 36.0, 400.0);
    assert_eq!(cursor_at(&mut rt, margin), Cursor::Default);
    assert_eq!(cursor_at(&mut rt, ((x0 + x1) / 2.0, y)), Cursor::Text, "between two words");
}

#[test]
fn with_the_select_tool_an_arrow_shows_where_there_is_no_text() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "This is the first column");
    let word = over_glyph(&rt, 0, first, 0.5);
    let places = [
        ("the left margin", over_page(&rt, 0, 36.0, 400.0)),
        // Figure 1, the gray box, spans page points (324, 172) to (540, 302).
        ("the figure", over_page(&rt, 0, 432.0, 237.0)),
        // Level with the column's first line, left of the page.
        ("the gray background", (drawn(&rt, 0)[0] - PAD / 2.0, word.1)),
    ];
    for (name, at) in places {
        assert_eq!(cursor_at(&mut rt, word), Cursor::Text, "over \"This\"");
        assert_eq!(cursor_at(&mut rt, at), Cursor::Default, "over {name}");
    }
}

#[test]
fn with_the_select_tool_an_arrow_shows_over_a_page_without_text() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "first column");
    let (x, y) = over_glyph(&rt, 0, first + 1, 0.5);
    assert_eq!(cursor_at(&mut rt, (x, y)), Cursor::Text);
    {
        // Without text, as before extraction; failed, so the workers leave it alone.
        let page = &mut rt.state.doc.as_mut().unwrap().pages[0];
        page.text = None;
        page.text_failed = true;
    }
    assert_eq!(cursor_at(&mut rt, (x + 1.0, y)), Cursor::Default, "over the same word");
}

#[test]
fn the_i_beam_stays_during_a_select_drag_that_leaves_the_text() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "first column");
    let word = over_glyph(&rt, 0, first + 1, 0.5);
    let margin = over_page(&rt, 0, 36.0, 400.0);
    rt.pointer_move(word.0, word.1);
    rt.pointer_down(word.0, word.1);
    assert_eq!(cursor_at(&mut rt, margin), Cursor::Text, "dragging over the margin");
    rt.pointer_up(margin.0, margin.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Default, "after the release");
}

#[test]
fn the_cursor_follows_the_content_that_moves_under_a_resting_pointer() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "The left column ends with this line.");
    let p = over_glyph(&rt, 0, first + 1, 0.5);
    assert_eq!(cursor_at(&mut rt, p), Cursor::Text, "over the left column's last line");
    // The second page's text ends near its top: below that, the pointer rests on blank paper.
    key(&mut rt, Key::Right);
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.page, 1);
    assert_eq!(rt.cursor(), Cursor::Default, "after scrolling to the second page");
    // Opening a document shows its first page, with the same line under the pointer.
    rt.drop_files(vec![SAMPLE.into()], Some(p));
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.page, 0);
    assert_eq!(rt.cursor(), Cursor::Text, "after opening the document again");
}

#[test]
fn the_i_beam_shows_once_the_text_under_a_resting_pointer_arrives() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "first column");
    let word = over_glyph(&rt, 0, first + 1, 0.5);
    {
        // Without text, as before extraction; failed for now, so the workers leave it alone.
        let page = &mut rt.state.doc.as_mut().unwrap().pages[0];
        page.text = None;
        page.text_failed = true;
    }
    assert_eq!(cursor_at(&mut rt, word), Cursor::Default, "no text yet");
    // Now the workers extract it, while the pointer rests.
    rt.state.doc.as_mut().unwrap().pages[0].text_failed = false;
    rt.state.per_doc.submitted.clear();
    settle(&mut rt);
    assert!(rt.state.doc.as_ref().unwrap().pages[0].text.is_some(), "the text arrived");
    assert_eq!(rt.cursor(), Cursor::Text);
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

#[test]
fn holding_space_makes_the_hand_tool_current_until_it_is_released() {
    let mut rt = app();
    let page = drawn(&rt, 0);
    let on_page = (page[0] + page[2] / 2.0, page[1] + page[3] / 2.0);
    space_down(&mut rt);
    assert_eq!(pressed_tool(&rt), "hand");
    assert_eq!(cursor_at(&mut rt, on_page), Cursor::Grab);
    space_up(&mut rt);
    assert_eq!(pressed_tool(&rt), "select");
    assert_ne!(cursor_at(&mut rt, on_page), Cursor::Grab);
}

#[test]
fn space_pressed_during_a_select_drag_lets_it_select_and_the_next_press_pans() {
    let mut rt = app();
    let (first, n) = find(&rt, 0, "This is the first column of the test document.");
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    let (x1, y1) = over_glyph(&rt, 0, first + n - 1, 0.9);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.frame(1.0 / 60.0);
    space_down(&mut rt);
    assert_eq!(rt.cursor(), Cursor::Text, "the I-beam stays during the select drag");
    rt.pointer_move(x1, y1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Text, "still the I-beam");
    rt.pointer_up(x1, y1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Grab, "the open hand once the drag ends");
    assert_eq!(copied(&mut rt), "This is the first column of the test\ndocument.");

    rt.frame(1.0); // a new click run
    let before = drawn(&rt, 0);
    drag(&mut rt, (x1, y1), &[(x1, y1 - 80.0)]);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 80.0)).abs() < 0.5, "the next press pans: {before:?} -> {after:?}");
    assert_eq!(copied(&mut rt), "This is the first column of the test\ndocument.", "and keeps the selection");
}

#[test]
fn space_released_during_a_pan_lets_it_finish_and_then_the_select_tool_is_back() {
    let mut rt = app();
    let v = rect(&rt, "viewport");
    let (x, y) = (v[0] + v[2] / 2.0, v[1] + v[3] - 100.0);
    let before = drawn(&rt, 0);
    space_down(&mut rt);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x, y - 50.0);
    rt.frame(1.0 / 60.0);
    space_up(&mut rt);
    assert_eq!(rt.cursor(), Cursor::Grabbing, "still panning");
    rt.pointer_move(x, y - 150.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x, y - 150.0);
    rt.frame(1.0 / 60.0);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 150.0)).abs() < 0.5, "the pan went on to the release: {before:?} -> {after:?}");
    assert_eq!(pressed_tool(&rt), "select");
    assert_ne!(rt.cursor(), Cursor::Grab, "no hand after the release");
}

#[test]
fn with_the_hand_tool_chosen_holding_space_changes_nothing() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    space_down(&mut rt);
    assert_eq!(pressed_tool(&rt), "hand");
    space_up(&mut rt);
    assert_eq!(pressed_tool(&rt), "hand", "releasing Space doesn't switch to the Select tool");
}

#[test]
fn losing_window_focus_while_space_is_held_brings_the_chosen_tool_back() {
    let mut rt = app();
    space_down(&mut rt);
    rt.window_focus(false);
    rt.frame(1.0 / 60.0);
    rt.window_focus(true);
    rt.frame(1.0 / 60.0);
    assert_eq!(pressed_tool(&rt), "select");
}

#[test]
fn losing_window_focus_mid_pan_ends_the_pan() {
    let mut rt = app();
    let page = drawn(&rt, 0);
    let (x, y) = (page[0] + page[2] / 2.0, page[1] + page[3] / 2.0);
    space_down(&mut rt);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x, y - 40.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Grabbing);
    rt.window_focus(false);
    rt.frame(1.0 / 60.0);
    rt.window_focus(true);
    rt.frame(1.0 / 60.0);
    // The release went to the other window; back here, the pointer just moves.
    assert_ne!(cursor_at(&mut rt, (x, y - 60.0)), Cursor::Grabbing, "no pan left over");
    let before = drawn(&rt, 0);
    rt.pointer_move(x, y - 120.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(drawn(&rt, 0), before, "moving the pointer doesn't pan");
}

#[test]
fn a_space_tap_changes_neither_the_scroll_offset_nor_the_tool() {
    let mut rt = app();
    let before = drawn(&rt, 0);
    space_down(&mut rt);
    space_up(&mut rt);
    settle(&mut rt);
    assert_eq!(drawn(&rt, 0), before, "Space doesn't scroll");
    assert_eq!(pressed_tool(&rt), "select");
}

#[test]
fn key_repeat_while_space_is_held_is_one_press() {
    let mut rt = app();
    space_down(&mut rt);
    for _ in 0..5 {
        rt.repeat_key(space());
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(pressed_tool(&rt), "hand");
    space_up(&mut rt);
    assert_eq!(pressed_tool(&rt), "select", "one release ends the hold");
}

#[test]
fn space_after_clicking_a_tool_button_still_holds_the_hand_tool() {
    let mut rt = app();
    click_on(&mut rt, "hand");
    click_on(&mut rt, "select");
    space_down(&mut rt);
    assert_eq!(pressed_tool(&rt), "hand");
    space_up(&mut rt);
    assert_eq!(pressed_tool(&rt), "select");
}

#[test]
fn space_with_a_modifier_leaves_the_tool_alone() {
    let mut rt = app();
    let page = drawn(&rt, 0);
    let on_page = (page[0] + page[2] / 2.0, page[1] + page[3] / 2.0);
    // Ctrl+Space switches input methods; none of these is a Space hold.
    for mods in [
        Mods { ctrl: true, ..Mods::default() },
        Mods { alt: true, ..Mods::default() },
        Mods { cmd: true, ..Mods::default() },
        Mods { logo: true, ..Mods::default() },
        Mods { shift: true, ..Mods::default() },
    ] {
        rt.key(KeyEvent { key: Key::Text(" ".into()), mods });
        rt.frame(1.0 / 60.0);
        assert_eq!(pressed_tool(&rt), "select", "{mods:?}");
        assert_ne!(cursor_at(&mut rt, on_page), Cursor::Grab, "{mods:?}");
    }
}

#[test]
fn without_a_document_space_does_nothing() {
    let mut rt = empty_app();
    space_down(&mut rt);
    drop_sample(&mut rt);
    assert_eq!(pressed_tool(&rt), "select");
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

#[test]
fn with_the_select_tool_a_middle_drag_pans_and_keeps_the_selection() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "template");
    let word = over_glyph(&rt, 0, first + 2, 0.5);
    click(&mut rt, word, 2);
    let before = drawn(&rt, 0);
    // Across a line of text, which a select drag would select.
    let (first, n) = find(&rt, 0, "This is the first column of the test document.");
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    let (x1, _) = over_glyph(&rt, 0, first + n - 1, 0.9);
    middle_drag(&mut rt, (x0, y0), &[(x0, y0 - 60.0), (x1, y0 - 150.0)]);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 150.0)).abs() < 0.5, "page moved up with the pointer: {before:?} -> {after:?}");
    assert_eq!(after[0], before[0], "and not sideways");
    assert_eq!(copied(&mut rt), "template", "the selection stayed");
}

#[test]
fn with_the_hand_tool_a_middle_drag_pans_the_same_way() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    let before = drawn(&rt, 0);
    let (x, y) = (before[0] + before[2] / 2.0, before[1] + before[3] / 2.0);
    middle_drag(&mut rt, (x, y), &[(x, y - 50.0), (x, y - 230.0)]);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 230.0)).abs() < 0.5, "{before:?} -> {after:?}");
}

#[test]
fn a_middle_pan_shows_the_closed_hand_and_a_primary_drag_still_selects_after_it() {
    let mut rt = app();
    let (first, n) = find(&rt, 0, "This is the first column of the test document.");
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    rt.pointer_move(x0, y0);
    rt.button_down(x0, y0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x0, y0 - 40.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Grabbing, "while panning");
    rt.pointer_move(x0, y0);
    rt.frame(1.0 / 60.0);
    rt.button_up(x0, y0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Text, "back over the text after the pan");

    rt.frame(1.0); // a new click run
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    let (x1, y1) = over_glyph(&rt, 0, first + n - 1, 0.9);
    drag(&mut rt, (x0, y0), &[(x1, y1)]);
    assert_eq!(copied(&mut rt), "This is the first column of the test\ndocument.");
}

// -- Fit width and Fit height ---------------------------------------------------------------------

/// The fixture's pages are 612 x 792 points, page 3 792 x 612: the widest and the tallest page
/// are both 792 points. The viewport is the window less the 44-point toolbar.
const VIEWPORT: (f32, f32) = (WINDOW.0, WINDOW.1 - 44.0);

#[test]
fn fit_height_fits_the_tallest_page_into_the_window_height() {
    let mut rt = app();
    click_on(&mut rt, "fitheight");
    settle(&mut rt);
    // (776 - 2 * 20) / 792
    assert!((rt.state.zoom - 0.929).abs() < 0.001, "{}", rt.state.zoom);
    let page = drawn(&rt, 0);
    assert!((page[3] - (VIEWPORT.1 - 2.0 * PAD)).abs() < 1.0, "a portrait page fills the height less PAD: {page:?}");
}

/// Which fit buttons the toolbar shows pressed: (Fit width, Fit height).
fn pressed_fits(rt: &Runtime<State>) -> (bool, bool) {
    let width = tool_button(rt, "fitwidth").expect("Fit width button");
    let height = tool_button(rt, "fitheight").expect("Fit height button");
    assert_eq!((width.0.as_str(), height.0.as_str()), ("Fit width", "Fit height"));
    (width.1, height.1)
}

#[test]
fn the_fit_that_is_on_has_its_button_pressed() {
    let mut rt = app();
    assert_eq!(pressed_fits(&rt), (true, false), "a document opens at Fit width");
    click_on(&mut rt, "fitheight");
    assert_eq!(pressed_fits(&rt), (false, true));
    click_on(&mut rt, "fitwidth");
    assert_eq!(pressed_fits(&rt), (true, false));
    // (1000 - 2 * 20) / 792
    assert!((rt.state.zoom - 1.212).abs() < 0.001, "{}", rt.state.zoom);
}

#[test]
fn the_fit_height_button_follows_fit_width() {
    let rt = app();
    let width = rt.presented("fitwidth").expect("Fit width drawn").0;
    let height = rt.presented("fitheight").expect("Fit height drawn").0;
    assert!(height[0] > width[0] + width[2] - 1.0 && (height[1] - width[1]).abs() < 0.5, "{width:?} then {height:?}");
}

/// Resizes the window to `w` x `h` points and lets the layout settle.
fn resize(rt: &mut Runtime<State>, w: f32, h: f32) {
    rt.set_viewport((w, h), 2.0);
    settle(rt);
}

#[test]
fn fit_height_zooms_in_past_200_percent() {
    let mut rt = app();
    resize(&mut rt, 1000.0, 2000.0);
    click_on(&mut rt, "fitheight");
    settle(&mut rt);
    // (2000 - 44 - 2 * 20) / 792
    assert!((rt.state.zoom - 2.419).abs() < 0.001, "{}", rt.state.zoom);
    assert_eq!(pressed_fits(&rt), (false, true), "still on, so it follows the window");
}

/// A window so wide that Fit width zooms past `MAX_ZOOM`: (7000 - 2 * 20) / 792 = 879 %.
fn fit_width_past_the_zoom_limit() -> Runtime<State> {
    let mut rt = app();
    resize(&mut rt, 7000.0, 1000.0);
    assert!((rt.state.zoom - 8.788).abs() < 0.001, "Fit width isn't capped at MAX_ZOOM: {}", rt.state.zoom);
    rt
}

#[test]
fn past_the_zoom_limit_zooming_in_stays_where_it_is() {
    let mut rt = fit_width_past_the_zoom_limit();
    let zoom = rt.state.zoom;
    let v = rect(&rt, "viewport");
    ctrl_wheel(&mut rt, v[0] + 300.0, v[1] + 300.0, 120.0);
    settle(&mut rt);
    assert_eq!(rt.state.zoom, zoom, "Ctrl+wheel up doesn't pull the zoom back to MAX_ZOOM");
    command(&mut rt, '=');
    settle(&mut rt);
    assert_eq!(rt.state.zoom, zoom, "Ctrl+plus has no step above");
}

#[test]
fn past_the_zoom_limit_zooming_out_works() {
    let mut rt = fit_width_past_the_zoom_limit();
    let v = rect(&rt, "viewport");
    ctrl_wheel(&mut rt, v[0] + 300.0, v[1] + 300.0, -120.0);
    settle(&mut rt);
    // 879 % / 1.2
    assert!((rt.state.zoom - 7.32).abs() < 0.01, "{}", rt.state.zoom);

    let mut rt = fit_width_past_the_zoom_limit();
    command(&mut rt, '-');
    settle(&mut rt);
    assert_eq!(rt.state.zoom, MAX_ZOOM, "Ctrl+minus steps down to the highest step");
}

#[test]
fn fit_width_follows_the_window_as_it_is_resized() {
    let mut rt = app();
    resize(&mut rt, 800.0, WINDOW.1);
    // (800 - 2 * 20) / 792
    assert!((rt.state.zoom - 0.960).abs() < 0.001, "{}", rt.state.zoom);
    let page = drawn(&rt, 2);
    assert!((page[2] - (800.0 - 2.0 * PAD)).abs() < 1.0, "the landscape page fills the width less PAD: {page:?}");
}

#[test]
fn fit_height_follows_the_window_as_it_is_resized() {
    let mut rt = app();
    click_on(&mut rt, "fitheight");
    resize(&mut rt, WINDOW.0, 620.0);
    // (620 - 44 - 2 * 20) / 792
    assert!((rt.state.zoom - 0.677).abs() < 0.001, "{}", rt.state.zoom);
    let page = drawn(&rt, 0);
    assert!((page[3] - (620.0 - 44.0 - 2.0 * PAD)).abs() < 1.0, "a portrait page fills the height less PAD: {page:?}");
}

#[test]
fn a_manual_zoom_turns_the_fit_off() {
    let mut rt = app();
    click_on(&mut rt, "fitheight");
    let v = rect(&rt, "viewport");
    ctrl_wheel(&mut rt, v[0] + 300.0, v[1] + 300.0, 120.0);
    settle(&mut rt);
    assert_eq!(pressed_fits(&rt), (false, false));
    let zoom = rt.state.zoom;
    resize(&mut rt, 840.0, 620.0);
    assert_eq!(rt.state.zoom, zoom, "the zoom no longer follows the window");

    click_on(&mut rt, "fitwidth");
    command(&mut rt, '=');
    settle(&mut rt);
    assert_eq!(pressed_fits(&rt), (false, false), "a zoom step turns it off too");
}

#[test]
fn ctrl_0_applies_fit_width() {
    let mut rt = app();
    click_on(&mut rt, "fitheight");
    command(&mut rt, '0');
    settle(&mut rt);
    assert_eq!(pressed_fits(&rt), (true, false));
    assert!((rt.state.zoom - 1.212).abs() < 0.001, "{}", rt.state.zoom);
}

#[test]
fn without_a_document_there_are_no_fit_buttons() {
    let rt = empty_app();
    assert!(tool_button(&rt, "fitwidth").is_none() && tool_button(&rt, "fitheight").is_none());
}

// -- View modes -----------------------------------------------------------------------------------

/// Which view mode's button the toolbar shows pressed.
fn pressed_view_mode(rt: &Runtime<State>) -> &'static str {
    let continuous = tool_button(rt, "continuous").expect("Continuous button");
    let single = tool_button(rt, "singlepage").expect("Single page button");
    assert_eq!((continuous.0.as_str(), single.0.as_str()), ("Continuous", "Single page"));
    match (continuous.1, single.1) {
        (true, false) => "continuous",
        (false, true) => "single page",
        other => panic!("exactly one view mode button pressed: (continuous, single page) = {other:?}"),
    }
}

#[test]
fn the_viewer_starts_in_continuous() {
    let rt = app();
    assert_eq!(pressed_view_mode(&rt), "continuous");
}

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

#[test]
fn single_page_shows_only_the_page_the_reader_is_on_whole_and_centered() {
    let mut rt = app();
    key(&mut rt, Key::Right);
    settle(&mut rt);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    assert_eq!(pressed_view_mode(&rt), "single page");
    assert_eq!(drawn_pages(&rt), [1]);
    // Fit page: the lower of Fit width (1000 - 2 * 20) / 792 and Fit height (776 - 2 * 20) / 792.
    assert!((rt.state.zoom - 0.929).abs() < 0.001, "{}", rt.state.zoom);
    assert_centered(drawn(&rt, 1), rect(&rt, "viewport"));
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3");
}

#[test]
fn leaving_single_page_turns_fit_page_into_fit_width_on_the_same_page() {
    let mut rt = app();
    key(&mut rt, Key::Right);
    settle(&mut rt);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    assert_eq!(pressed_fits(&rt), (false, false), "Fit page has no button");
    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert_eq!(pressed_view_mode(&rt), "continuous");
    assert_eq!(pressed_fits(&rt), (true, false));
    assert!((rt.state.zoom - 1.212).abs() < 0.001, "{}", rt.state.zoom);
    assert_eq!(drawn_pages(&rt), [0, 1, 2]);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3");
    let (top, v) = (drawn(&rt, 1)[1], rect(&rt, "viewport"));
    assert!((top - v[1]).abs() < 0.5, "page 2's top at the view's: {top} in {v:?}");
}

#[test]
fn leaving_single_page_with_gray_above_the_page_lands_at_the_pages_top() {
    let mut rt = app();
    // A wide, low window: Fit page (316 - 2 * 20) / 792 leaves PAD above the page, and Fit
    // width (2000 - 2 * 20) / 792 is about seven times that zoom.
    resize(&mut rt, 2000.0, 360.0);
    key(&mut rt, Key::Right);
    settle(&mut rt);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert!((rt.state.zoom - 2.475).abs() < 0.001, "{}", rt.state.zoom);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3");
    let (top, v) = (drawn(&rt, 1)[1], rect(&rt, "viewport"));
    assert!((top - v[1]).abs() < 0.5, "page 2's top at the view's: {top} in {v:?}");
}

/// The point of page `page` at the viewport's top left, in page points.
fn page_point_at_top(rt: &Runtime<State>, page: usize) -> (f32, f32) {
    let (d, v, z) = (drawn(rt, page), rect(rt, "viewport"), rt.state.zoom);
    ((v[0] - d[0]) / z, (v[1] - d[1]) / z)
}

#[test]
fn leaving_single_page_keeps_a_zoom_chosen_by_hand_and_the_page_point_at_the_top() {
    let mut rt = app();
    key(&mut rt, Key::Right);
    settle(&mut rt);
    click_on(&mut rt, "singlepage");
    for _ in 0..4 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    assert_eq!(rt.state.zoom, 1.5);
    // Down into the page, and right a little: wider than the view in Continuous.
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    drag(&mut rt, mid, &[(mid.0, mid.1 - 300.0)]);
    let before = page_point_at_top(&rt, 1);
    assert!(before.1 > 150.0, "{before:?}");

    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert_eq!(rt.state.zoom, 1.5, "the zoom stays");
    assert_eq!(pressed_fits(&rt), (false, false));
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3");
    let after = page_point_at_top(&rt, 1);
    assert!((after.0 - before.0).abs() < 1.0 && (after.1 - before.1).abs() < 1.0, "{before:?} -> {after:?}");
}

#[test]
fn entering_single_page_always_applies_fit_page() {
    let mut rt = app();
    click_on(&mut rt, "fitheight");
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    assert!(
        (rt.state.zoom - 0.929).abs() < 0.001 && pressed_fits(&rt) == (false, false),
        "after Fit height: {}",
        rt.state.zoom
    );

    click_on(&mut rt, "continuous");
    command(&mut rt, '=');
    settle(&mut rt);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    assert!((rt.state.zoom - 0.929).abs() < 0.001, "after a manual zoom: {}", rt.state.zoom);

    // Choosing Single page again while it's on gets back to Fit page.
    command(&mut rt, '=');
    settle(&mut rt);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    assert!((rt.state.zoom - 0.929).abs() < 0.001, "chosen again: {}", rt.state.zoom);
    assert_eq!(pressed_view_mode(&rt), "single page");
}

#[test]
fn choosing_continuous_while_it_is_on_does_nothing() {
    let mut rt = app();
    let v = rect(&rt, "viewport");
    rt.wheel_event(WheelEvent::new(0.0, -300.0).at(v[0] + 300.0, v[1] + 300.0));
    command(&mut rt, '=');
    settle(&mut rt);
    let (zoom, before) = (rt.state.zoom, drawn(&rt, 0));
    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert_eq!((rt.state.zoom, drawn(&rt, 0)), (zoom, before));
    assert_eq!(pressed_view_mode(&rt), "continuous");
}

#[test]
fn fit_width_or_height_chosen_in_single_page_is_kept_when_leaving_it() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    click_on(&mut rt, "fitheight");
    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert_eq!(pressed_fits(&rt), (false, true));
    click_on(&mut rt, "singlepage");
    click_on(&mut rt, "fitwidth");
    settle(&mut rt);
    assert!((rt.state.zoom - 1.212).abs() < 0.001, "Fit width in Single page: {}", rt.state.zoom);
    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert_eq!(pressed_fits(&rt), (true, false));
}

#[test]
fn the_view_mode_stays_when_another_document_is_opened_which_in_single_page_applies_fit_page() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    key(&mut rt, Key::End);
    command(&mut rt, '=');
    settle(&mut rt);
    drop_sample(&mut rt);
    assert_eq!(pressed_view_mode(&rt), "single page");
    assert!((rt.state.zoom - 0.929).abs() < 0.001, "{}", rt.state.zoom);
    assert_eq!(drawn_pages(&rt), [0]);
    assert_centered(drawn(&rt, 0), rect(&rt, "viewport"));
}

#[test]
fn in_single_page_the_arrows_the_page_buttons_and_home_end_turn_the_page_landing_at_its_top() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    for _ in 0..5 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    assert_eq!(rt.state.zoom, 2.0, "wider and taller than the view");
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    drag(&mut rt, mid, &[(mid.0 + 5000.0, mid.1 + 5000.0)]);
    drag(&mut rt, mid, &[(mid.0 - 100.0, mid.1 - 300.0)]);
    assert_eq!(rt.state.scroll.get(), [100.0, 300.0]);

    /// What turns the page, and to which page.
    type Turn = (&'static str, fn(&mut Runtime<State>), usize);
    let turns: [Turn; 6] = [
        ("Right", |rt| key(rt, Key::Right), 1),
        ("›", |rt| click_on(rt, "next"), 2),
        ("‹", |rt| click_on(rt, "prev"), 1),
        ("Left", |rt| key(rt, Key::Left), 0),
        ("End", |rt| key(rt, Key::End), 2),
        ("Home", |rt| key(rt, Key::Home), 0),
    ];
    for (name, turn, page) in turns {
        turn(&mut rt);
        rt.frame(1.0 / 60.0);
        assert_eq!(drawn_pages(&rt), [page], "{name}");
        assert_eq!(shown_text(&rt, "pageno"), format!("{} / 3", page + 1), "{name}");
        assert!(
            (drawn(&rt, page)[1] - (v[1] + PAD)).abs() < 0.5,
            "{name} lands at the page's top: {:?}",
            drawn(&rt, page)
        );
        assert_eq!(rt.state.scroll.get()[0], 100.0, "{name} keeps the horizontal offset");
    }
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

/// Asserts that the reader sees only page `page`, drawn with its top `top` points below the
/// viewport's top, and the view scrolled `x` points right.
#[track_caller]
fn assert_shows(rt: &Runtime<State>, page: usize, top: f32, x: f32, what: &str) {
    assert_eq!(drawn_pages(rt), [page], "{what}");
    assert_eq!(shown_text(rt, "pageno"), format!("{} / 3", page + 1), "{what}");
    let (d, v) = (drawn(rt, page), rect(rt, "viewport"));
    assert!((d[1] - (v[1] + top)).abs() < 0.5, "{what}: page top at {top} below the view's: {d:?} in {v:?}");
    assert_eq!(rt.state.scroll.get()[0], x, "{what} keeps the horizontal offset");
}

/// How far below the viewport's top page `page`'s top is drawn when the view is at its bottom.
fn top_at_bottom(rt: &Runtime<State>, page: usize) -> f32 {
    let (d, v) = (drawn(rt, page), rect(rt, "viewport"));
    v[3] - PAD - d[3]
}

#[test]
fn in_single_page_page_down_and_page_up_turn_the_page_landing_at_its_top_even_zoomed_in() {
    let mut rt = single_page_zoomed_in();
    for (k, page) in [(Key::PageDown, 1), (Key::PageDown, 2), (Key::PageUp, 1), (Key::PageUp, 0)] {
        let what = format!("{k:?} to page {}", page + 1);
        key(&mut rt, k);
        rt.frame(1.0 / 60.0);
        assert_shows(&rt, page, PAD, 100.0, &what);
    }
    // A page that fits the window turns the same way.
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    key(&mut rt, Key::PageDown);
    rt.frame(1.0 / 60.0);
    assert_eq!((drawn_pages(&rt), shown_text(&rt, "pageno")), (vec![1], "2 / 3".into()));
}

fn press(rt: &mut Runtime<State>, k: Key, times: usize) {
    for _ in 0..times {
        key(rt, k.clone());
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn in_single_page_down_and_up_scroll_60_points_within_the_page_and_turn_it_at_its_edges() {
    let mut rt = single_page_zoomed_in();
    press(&mut rt, Key::Down, 1);
    assert_shows(&rt, 0, PAD - 360.0, 100.0, "Down scrolls");
    press(&mut rt, Key::Up, 6);
    assert_shows(&rt, 0, PAD, 100.0, "Up scrolls to the top");
    press(&mut rt, Key::Up, 1);
    assert_shows(&rt, 0, PAD, 100.0, "Up at the top of the first page");

    // (1584 + 2 * 20 - 776) / 60: 14 presses and a short one to the bottom.
    press(&mut rt, Key::Down, 14);
    assert_shows(&rt, 0, PAD - 840.0, 100.0, "Down scrolls to near the bottom");
    press(&mut rt, Key::Down, 1);
    let bottom = top_at_bottom(&rt, 0);
    assert_shows(&rt, 0, bottom, 100.0, "Down stops at the bottom");
    press(&mut rt, Key::Down, 1);
    assert_shows(&rt, 1, PAD, 100.0, "Down at the bottom turns to the next page's top");
    press(&mut rt, Key::Up, 1);
    assert_shows(&rt, 0, bottom, 100.0, "Up at the top turns to the previous page's bottom");

    key(&mut rt, Key::End);
    press(&mut rt, Key::Down, 20);
    let bottom = top_at_bottom(&rt, 2);
    assert_shows(&rt, 2, bottom, 100.0, "Down at the bottom of the last page");
}

#[test]
fn in_single_page_each_key_press_acts_on_its_own() {
    let mut rt = single_page_zoomed_in();
    for _ in 0..3 {
        key(&mut rt, Key::Down);
    }
    rt.frame(1.0 / 60.0);
    assert_shows(&rt, 0, PAD - 480.0, 100.0, "three Downs in one frame");

    // Pages that fit the window: each press is a turn, without waiting for the last one.
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    for k in [Key::Down, Key::Down, Key::Up] {
        key(&mut rt, k);
    }
    rt.frame(1.0 / 60.0);
    assert_eq!((drawn_pages(&rt), shown_text(&rt, "pageno")), (vec![1], "2 / 3".into()));
}

#[test]
fn in_continuous_page_down_page_up_down_and_up_scroll_as_before() {
    let mut rt = app();
    let v = rect(&rt, "viewport");
    for (k, y) in
        [(Key::PageDown, 0.9 * v[3]), (Key::Down, 0.9 * v[3] + 60.0), (Key::Up, 0.9 * v[3]), (Key::PageUp, 0.0)]
    {
        let what = format!("{k:?}");
        key(&mut rt, k);
        settle(&mut rt);
        assert!((rt.state.scroll.get()[1] - y).abs() < 0.5, "{what} scrolls to {y}: {:?}", rt.state.scroll.get());
    }
}

#[test]
fn in_single_page_page_up_and_page_down_do_nothing_past_the_first_and_last_page() {
    let mut rt = single_page_zoomed_in();
    key(&mut rt, Key::PageUp);
    rt.frame(1.0 / 60.0);
    assert_shows(&rt, 0, PAD - 300.0, 100.0, "PageUp on the first page");
    key(&mut rt, Key::End);
    key(&mut rt, Key::Down);
    settle(&mut rt);
    let top = drawn(&rt, 2)[1] - rect(&rt, "viewport")[1];
    key(&mut rt, Key::PageDown);
    rt.frame(1.0 / 60.0);
    assert_shows(&rt, 2, top, 100.0, "PageDown on the last page");
}

#[test]
fn switching_view_mode_keeps_the_selection() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "template");
    let word = over_glyph(&rt, 0, first + 2, 0.5);
    click(&mut rt, word, 2);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    assert_eq!(copied(&mut rt), "template");
    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert_eq!(copied(&mut rt), "template");
}

#[test]
fn a_pan_in_single_page_stops_at_the_pages_edges_with_pad_around_it_and_never_turns_the_page() {
    let mut rt = app();
    key(&mut rt, Key::Right);
    click_on(&mut rt, "singlepage");
    for _ in 0..5 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);

    drag(&mut rt, mid, &[(mid.0 + 5000.0, mid.1 + 5000.0)]);
    let page = drawn(&rt, 1);
    assert!(
        (page[0] - (v[0] + PAD)).abs() < 0.5 && (page[1] - (v[1] + PAD)).abs() < 0.5,
        "PAD at the top left: {page:?} in {v:?}"
    );
    assert_eq!((drawn_pages(&rt), shown_text(&rt, "pageno")), (vec![1], "2 / 3".into()));

    drag(&mut rt, mid, &[(mid.0 - 5000.0, mid.1 - 5000.0)]);
    let page = drawn(&rt, 1);
    let (right, bottom) = (page[0] + page[2], page[1] + page[3]);
    assert!(
        (right + PAD - (v[0] + v[2])).abs() < 0.5 && (bottom + PAD - (v[1] + v[3])).abs() < 0.5,
        "PAD at the bottom right: {page:?} in {v:?}"
    );
    assert_eq!((drawn_pages(&rt), shown_text(&rt, "pageno")), (vec![1], "2 / 3".into()));
}

#[test]
fn a_select_drag_in_single_page_autoscrolls_to_the_pages_edge_and_no_further() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    for _ in 0..5 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    key(&mut rt, Key::Home);
    rt.frame(1.0 / 60.0);
    let v = rect(&rt, "viewport");
    let (first, _) = find(&rt, 0, "This is the first column");
    let (x, y) = over_glyph(&rt, 0, first, 0.1);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    // Far below the view, held there for 5 s.
    rt.pointer_move(x, v[1] + v[3] + 200.0);
    for _ in 0..300 {
        rt.frame(1.0 / 60.0);
    }
    let page = drawn(&rt, 0);
    assert!((page[1] + page[3] + PAD - (v[1] + v[3])).abs() < 0.5, "at the page's bottom: {page:?} in {v:?}");
    assert_eq!((drawn_pages(&rt), shown_text(&rt, "pageno")), (vec![0], "1 / 3".into()));
    rt.pointer_up(x, v[1] + v[3] + 200.0);
    rt.frame(1.0 / 60.0);
    assert!(copied(&mut rt).starts_with("This is the first column"), "it selected down the page");
}

#[test]
fn in_single_page_shift_click_after_a_page_turn_extends_the_selection_across_pages() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    let (first, _) = find(&rt, 0, "template");
    let at = over_glyph(&rt, 0, first + 2, 0.5);
    click(&mut rt, at, 2);
    key(&mut rt, Key::Right);
    settle(&mut rt);
    let (first, n) = find(&rt, 1, "2 Second Page");
    let at = over_glyph(&rt, 1, first + n - 1, 0.9);
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods { shift: true, ..Mods::default() }));
    rt.frame(1.0); // a new click run
    click(&mut rt, at, 1);
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods::default()));
    let text = copied(&mut rt);
    assert!(text.starts_with("template.\nThe left column ends") && text.ends_with("2 Second Page"), "{text:?}");
}

#[test]
fn in_single_page_ctrl_a_and_ctrl_c_copy_the_whole_document() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    command(&mut rt, 'a');
    rt.frame(1.0 / 60.0);
    let all = copied(&mut rt);
    assert!(
        all.starts_with("Viewer Test Document")
            && all.contains("2 Second Page")
            && all.trim_end().ends_with("9813083220"),
        "{all:?}"
    );
}

#[test]
fn fit_page_follows_the_window_and_fits_the_widest_page_in_a_narrow_one() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    key(&mut rt, Key::End);
    resize(&mut rt, 600.0, WINDOW.1);
    // Fit width (600 - 2 * 20) / 792 is now the lower one: the landscape page fills the width.
    assert!((rt.state.zoom - 0.707).abs() < 0.001, "{}", rt.state.zoom);
    let page = drawn(&rt, 2);
    assert!((page[2] - (600.0 - 2.0 * PAD)).abs() < 1.0, "{page:?}");
    assert_centered(page, rect(&rt, "viewport"));
    // Fit page, neither Fit width nor Fit height (their buttons are in the More menu here).
    assert_eq!(rt.state.fit, Some(Fit::Page));

    resize(&mut rt, WINDOW.0, 620.0);
    // Fit height (620 - 44 - 2 * 20) / 792.
    assert!((rt.state.zoom - 0.677).abs() < 0.001, "{}", rt.state.zoom);
    assert_centered(drawn(&rt, 2), rect(&rt, "viewport"));
}

#[test]
fn fit_width_and_fit_height_follow_the_window_in_single_page_too() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    click_on(&mut rt, "fitwidth");
    resize(&mut rt, 840.0, WINDOW.1);
    assert!((rt.state.zoom - 1.010).abs() < 0.001, "{}", rt.state.zoom);
    click_on(&mut rt, "fitheight");
    resize(&mut rt, 840.0, 620.0);
    assert!((rt.state.zoom - 0.677).abs() < 0.001, "{}", rt.state.zoom);
    assert_eq!(pressed_fits(&rt), (false, true));
}

#[test]
fn without_a_document_there_are_no_view_mode_buttons() {
    let rt = empty_app();
    assert!(tool_button(&rt, "continuous").is_none() && tool_button(&rt, "singlepage").is_none());
}

#[test]
fn the_view_mode_buttons_follow_the_tool_buttons_after_a_gap_and_have_tooltips() {
    let mut rt = app();
    let select = rt.presented("select").expect("drawn").0;
    let continuous = rt.presented("continuous").expect("drawn").0;
    let single = rt.presented("singlepage").expect("drawn").0;
    let prev = rt.presented("prev").expect("drawn").0;
    assert!(continuous[0] > select[0] + select[2] + 4.0, "a gap after the tools: {select:?} {continuous:?}");
    assert!(
        single[0] >= continuous[0] + continuous[2] - 0.5 && prev[0] > single[0] + single[2] + 4.0,
        "{continuous:?} {single:?} {prev:?}"
    );
    for (key, tip) in [("continuous", "Continuous"), ("singlepage", "Single page")] {
        let [x, y, w, h] = rt.presented(key).expect("drawn").0;
        rt.pointer_move(x + w / 2.0, y + h / 2.0);
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.help_tooltip().map(|(text, _)| text), Some(tip), "resting on {key}");
    }
}

#[test]
fn single_page_has_the_neighboring_pages_rendered_ahead() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    key(&mut rt, Key::Right);
    settle(&mut rt);
    // Rendered at Fit page, not still at the Fit width they had in Continuous.
    let s = &rt.state;
    for page in [0, 2] {
        let have = s.doc.as_ref().unwrap().pages[page].rendered_scale();
        assert!((have - s.zoom * 2.0).abs() / (s.zoom * 2.0) < 0.15, "page {page} ready at {}: {have}", s.zoom * 2.0);
    }
    key(&mut rt, Key::Right);
    rt.frame(1.0 / 60.0);
    assert_eq!(drawn_pages(&rt), [2]);
}

/// What the text element `key` shows.
fn shown_text(rt: &Runtime<State>, key: &str) -> String {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .and_then(|e| e.text)
        .unwrap_or_else(|| panic!("no text {key}"))
}

// -- Single page: the wheel -----------------------------------------------------------------------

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

#[test]
fn in_single_page_a_wheel_notch_turns_a_page_that_fits_the_window() {
    let mut rt = single_page();
    wheel(&mut rt, WheelEvent::new(0.0, -NOTCH));
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 1);
    wheel(&mut rt, WheelEvent::new(0.0, -NOTCH));
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 2);
    wheel(&mut rt, WheelEvent::new(0.0, NOTCH));
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 1);
    assert_centered(drawn(&rt, 1), rect(&rt, "viewport"));
}

#[test]
fn in_single_page_a_fast_spin_turns_a_page_that_fits_the_window_once_per_notch() {
    // No pause after a turn: with nothing to scroll on the new page, each notch turns.
    let mut rt = single_page();
    for _ in 0..2 {
        wheel(&mut rt, WheelEvent::new(0.0, -NOTCH));
        rt.frame(0.02);
        rt.frame(0.02);
    }
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 2, "two notches 40 ms apart");
    wheel(&mut rt, WheelEvent::new(0.0, NOTCH));
    rt.frame(0.02);
    wheel(&mut rt, WheelEvent::new(0.0, NOTCH));
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 0, "and back");
}

#[test]
fn in_single_page_a_mouse_wheel_notch_of_any_size_turns_the_page_at_its_edge() {
    let mut rt = single_page();
    // A notch is 40 points on macOS and 100 on Windows.
    for (dy, page) in [(-40.0, 1), (-100.0, 2), (40.0, 1), (100.0, 0)] {
        wheel_settled(&mut rt, dy);
        assert_eq!(shown_page(&rt), page, "a notch of {dy}");
    }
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

/// How far below the viewport's top the shown page's top is drawn, and how far above its
/// bottom the page's bottom is (negative: beyond the edge).
fn page_margins(rt: &Runtime<State>) -> (f32, f32) {
    let (page, v) = (drawn(rt, shown_page(rt)), rect(rt, "viewport"));
    (page[1] - v[1], v[1] + v[3] - (page[1] + page[3]))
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

#[test]
fn in_single_page_the_wheel_scrolls_a_zoomed_page_then_turns_it_after_a_notch_at_its_edge() {
    let mut rt = zoomed_single_page();
    wheel_settled(&mut rt, -NOTCH);
    assert_eq!((shown_page(&rt), page_margins(&rt).0), (0, PAD - NOTCH), "scrolled within the page");
    // On to the bottom: 1624 points of page and PAD in a 776 point view.
    for _ in 0..7 {
        wheel_settled(&mut rt, -NOTCH);
    }
    assert_eq!((shown_page(&rt), page_margins(&rt).1), (0, PAD), "at the bottom");

    // Half a notch of touchpad travel past the edge doesn't turn; the other half does, landing
    // at the top.
    precise_settled(&mut rt, -NOTCH / 2.0);
    assert_eq!((shown_page(&rt), page_margins(&rt).1), (0, PAD));
    precise_settled(&mut rt, -NOTCH / 2.0);
    assert_eq!((shown_page(&rt), page_margins(&rt).0), (1, PAD), "the next page from its top");
    assert_eq!(rt.state.scroll.get()[0], 100.0, "the horizontal offset kept");

    // Back: a notch at the top turns to the previous page, landing at its bottom.
    wheel_settled(&mut rt, NOTCH);
    assert_eq!((shown_page(&rt), page_margins(&rt).1), (0, PAD), "the previous page from its bottom");
    assert_eq!(rt.state.scroll.get()[0], 100.0, "the horizontal offset kept");

    // A scroll inside the page starts the build-up over.
    precise_settled(&mut rt, -NOTCH / 2.0);
    wheel_settled(&mut rt, NOTCH);
    wheel_settled(&mut rt, -NOTCH);
    precise_settled(&mut rt, -NOTCH / 2.0);
    assert_eq!((shown_page(&rt), page_margins(&rt).1), (0, PAD), "half a notch since the scroll");
    precise_settled(&mut rt, -NOTCH / 2.0);
    assert_eq!(shown_page(&rt), 1);
}

#[test]
fn in_single_page_a_fast_spin_turns_a_zoomed_page_once_per_200_ms() {
    let mut rt = zoomed_single_page();
    for _ in 0..8 {
        wheel_settled(&mut rt, -NOTCH);
    }
    assert_eq!((shown_page(&rt), page_margins(&rt).1), (0, PAD), "at the bottom");
    // Three notches in one frame, as a fast wheel delivers them: one turn, to the page's top.
    for _ in 0..3 {
        wheel(&mut rt, WheelEvent::new(0.0, -NOTCH));
    }
    rt.frame(1.0 / 60.0);
    assert_eq!((shown_page(&rt), page_margins(&rt).0), (1, PAD));
    // More notches about 40 ms apart: dropped until 200 ms after the turn.
    for _ in 0..4 {
        rt.frame(0.025);
        wheel(&mut rt, WheelEvent::new(0.0, -NOTCH));
        rt.frame(1.0 / 60.0);
        assert_eq!((shown_page(&rt), page_margins(&rt).0), (1, PAD));
    }
    rt.frame(0.05);
    wheel(&mut rt, WheelEvent::new(0.0, -NOTCH));
    settle(&mut rt);
    assert_eq!((shown_page(&rt), page_margins(&rt).0), (1, PAD - NOTCH), "200 ms after the turn, it scrolls");
}

#[test]
fn in_single_page_a_wheel_spinning_on_after_a_turn_scrolls_the_new_page_once_the_pause_is_over() {
    let mut rt = zoomed_single_page();
    for _ in 0..8 {
        wheel_settled(&mut rt, -NOTCH);
    }
    assert_eq!((shown_page(&rt), page_margins(&rt).1), (0, PAD), "at the bottom");
    // Notches 40 ms apart for 400 ms: one wheel gesture to Rune.
    for _ in 0..10 {
        wheel(&mut rt, WheelEvent::new(0.0, -NOTCH));
        rt.frame(0.02);
        rt.frame(0.02);
    }
    settle(&mut rt);
    let top = page_margins(&rt).0;
    assert_eq!(shown_page(&rt), 1);
    assert!((PAD - 6.0 * NOTCH..=PAD - 3.0 * NOTCH).contains(&top), "scrolled within the page after 200 ms: {top}");
}

/// A touchpad gesture: began, moved by `steps` precise deltas of `dy` a frame apart, ended.
fn touchpad(rt: &mut Runtime<State>, dy: f32, steps: usize) {
    use rune::GesturePhase::{Began, Ended, Moved};
    wheel(rt, WheelEvent::new(0.0, 0.0).phase(Began).precise(true));
    for _ in 0..steps {
        wheel(rt, WheelEvent::new(0.0, dy).phase(Moved).precise(true));
        rt.frame(1.0 / 60.0);
    }
    wheel(rt, WheelEvent::new(0.0, 0.0).phase(Ended).precise(true));
}

#[test]
fn in_single_page_small_touchpad_steps_add_up_to_a_page_turn() {
    let mut rt = single_page();
    touchpad(&mut rt, -10.0, 11);
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 0, "110 points");
    touchpad(&mut rt, -5.0, 2);
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 1, "120 points");
}

#[test]
fn in_single_page_the_coasting_after_a_touchpad_flick_never_turns_the_page() {
    let mut rt = single_page();
    touchpad(&mut rt, -10.0, 5);
    // The momentum begins as the fingers lift (macOS), and coasts on for a second.
    touchpad(&mut rt, -30.0, 60);
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 0);
}

#[test]
fn in_single_page_a_sideways_wheel_scrolls_within_the_page_and_never_turns_it() {
    use rune::GesturePhase::{Began, Ended, Moved};
    let mut rt = zoomed_single_page();
    key(&mut rt, Key::Right);
    settle(&mut rt);
    assert_eq!((shown_page(&rt), rt.state.scroll.get()), (1, [100.0, 0.0]), "at the top of page 2");
    // Mostly sideways, a little up: 128 points up in all.
    for _ in 0..32 {
        wheel(&mut rt, WheelEvent::new(-5.0, 4.0));
        settle(&mut rt);
    }
    assert_eq!((shown_page(&rt), rt.state.scroll.get()), (1, [260.0, 0.0]));
    // A touchpad swipe to the left.
    wheel(&mut rt, WheelEvent::new(0.0, 0.0).phase(Began).precise(true));
    for _ in 0..5 {
        wheel(&mut rt, WheelEvent::new(10.0, 0.0).phase(Moved).precise(true));
        rt.frame(1.0 / 60.0);
    }
    wheel(&mut rt, WheelEvent::new(0.0, 0.0).phase(Ended).precise(true));
    settle(&mut rt);
    assert_eq!((shown_page(&rt), rt.state.scroll.get()), (1, [210.0, 0.0]));
}

#[test]
fn in_single_page_a_wheel_gesture_that_starts_vertical_scrolls_sideways_too() {
    use rune::GesturePhase::{Began, Ended, Moved};
    let mut rt = zoomed_single_page();
    wheel_settled(&mut rt, -NOTCH);
    assert_eq!(rt.state.scroll.get(), [100.0, 120.0]);
    // One touchpad gesture: down, down and to the right, then right only.
    wheel(&mut rt, WheelEvent::new(0.0, 0.0).phase(Began).precise(true));
    for (dx, dy) in [(0.0, -10.0), (-10.0, -20.0), (-30.0, 0.0)] {
        wheel(&mut rt, WheelEvent::new(dx, dy).phase(Moved).precise(true));
        rt.frame(1.0 / 60.0);
    }
    wheel(&mut rt, WheelEvent::new(0.0, 0.0).phase(Ended).precise(true));
    settle(&mut rt);
    assert_eq!((shown_page(&rt), rt.state.scroll.get()), (0, [140.0, 150.0]));
}

#[test]
fn in_single_page_the_wheel_does_nothing_past_the_first_and_last_page() {
    let mut rt = single_page();
    let before = drawn(&rt, 0);
    for _ in 0..3 {
        wheel_settled(&mut rt, NOTCH);
    }
    assert_eq!((shown_page(&rt), drawn(&rt, 0)), (0, before));
    key(&mut rt, Key::End);
    settle(&mut rt);
    let before = drawn(&rt, 2);
    for _ in 0..3 {
        wheel_settled(&mut rt, -NOTCH);
    }
    assert_eq!((shown_page(&rt), drawn(&rt, 2)), (2, before));
}

#[test]
fn in_single_page_ctrl_wheel_zooms_and_never_turns_the_page() {
    let mut rt = single_page();
    let (before, v) = (rt.state.zoom, rect(&rt, "viewport"));
    ctrl_wheel(&mut rt, v[0] + v[2] / 2.0, v[1] + v[3] / 2.0, -NOTCH);
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 0);
    assert!((rt.state.zoom - before / 1.2).abs() < 0.01, "zoomed out a notch: {before} -> {}", rt.state.zoom);
}

#[test]
fn in_single_page_turning_the_wheel_back_starts_the_build_up_over() {
    let mut rt = single_page();
    wheel_settled(&mut rt, -NOTCH);
    precise_settled(&mut rt, -100.0);
    precise_settled(&mut rt, 30.0);
    precise_settled(&mut rt, -100.0);
    assert_eq!(shown_page(&rt), 1, "100 points forward since the wheel turned back");
    precise_settled(&mut rt, -20.0);
    assert_eq!(shown_page(&rt), 2);
}

#[test]
fn in_single_page_moving_by_other_means_starts_the_build_up_over() {
    let mut rt = single_page();
    precise_settled(&mut rt, -NOTCH / 2.0);
    key(&mut rt, Key::Right);
    settle(&mut rt);
    precise_settled(&mut rt, -NOTCH / 2.0);
    assert_eq!(shown_page(&rt), 1, "half a notch on this page");

    // A pan away from the bottom and back.
    let mut rt = zoomed_single_page();
    for _ in 0..8 {
        wheel_settled(&mut rt, -NOTCH);
    }
    precise_settled(&mut rt, -NOTCH / 2.0);
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    drag(&mut rt, mid, &[(mid.0, mid.1 + 50.0)]);
    drag(&mut rt, mid, &[(mid.0, mid.1 - 100.0)]);
    assert_eq!(page_margins(&rt).1, PAD, "back at the bottom");
    precise_settled(&mut rt, -NOTCH / 2.0);
    assert_eq!(shown_page(&rt), 0, "half a notch since the pan");
}

// -- Positions as page points ---------------------------------------------------------------

#[test]
fn the_position_at_the_views_top_left_after_home_is_just_above_and_left_of_the_first_page() {
    let mut rt = app();
    key(&mut rt, Key::End);
    key(&mut rt, Key::Home);
    settle(&mut rt);
    let z = rt.state.zoom;
    let doc = rt.state.doc.as_ref().unwrap();
    // Fit width puts PAD left of the widest page (the landscape one); the first page is
    // narrower and centered. Home leaves half the gap above it.
    let left = (doc.max_w - doc.pages[0].size[0]) / 2.0 + PAD / z;
    let pos = rt.state.here().expect("a position");
    assert_eq!(pos.page, 0);
    assert!((pos.point.x as f32 + left).abs() < 1.0 / z, "{pos:?} at zoom {z}");
    assert!((pos.point.y as f32 + GAP / 2.0 / z).abs() < 1.0 / z, "{pos:?} at zoom {z}");
}

#[test]
fn a_position_read_at_a_viewport_point_scrolls_back_to_where_the_view_is() {
    for single in [false, true] {
        let mut rt = app();
        if single {
            click_on(&mut rt, "singlepage");
        }
        let v = rect(&rt, "viewport");
        let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
        for zoom_ins in [0, 2, 3] {
            for _ in 0..zoom_ins {
                command(&mut rt, '=');
            }
            settle(&mut rt);
            // Into the document, and sideways where it's wider than the view.
            type_key(&mut rt, "h", Mods::default());
            drag(&mut rt, mid, &[(mid.0 - 80.0, mid.1 - 250.0)]);
            let scroll = rt.state.scroll.get();
            for at in [[0.0, 0.0], [v[2] / 2.0, v[3] / 3.0], [v[2] - 1.0, v[3] - 1.0]] {
                let pos = rt.state.position_at(at).expect("a position");
                let back = rt.state.scroll_for(pos, at).expect("a scroll offset");
                let off = (back[0] - scroll[0]).abs().max((back[1] - scroll[1]).abs());
                assert!(
                    off < 0.01,
                    "single {single}, zoom {}, at {at:?}: {pos:?} scrolls to {back:?}, not {scroll:?}",
                    rt.state.zoom
                );
            }
        }
    }
}

#[test]
fn in_single_page_the_scroll_for_any_pages_corner_is_past_the_gray_margin_whichever_page_shows() {
    let mut rt = single_page_zoomed_in();
    for shown in [0, 2] {
        if shown > 0 {
            key(&mut rt, Key::End);
            settle(&mut rt);
        }
        assert_eq!(shown_page(&rt), shown);
        for page in 0..3 {
            let corner = Position { page, point: Point::new(0.0, 0.0) };
            assert_eq!(
                rt.state.scroll_for(corner, [0.0, 0.0]),
                Some([PAD, PAD]),
                "page {page} with page {shown} shown"
            );
        }
    }
}

#[test]
fn in_single_page_ctrl_wheel_zooms_about_the_pointer_without_moving_the_page() {
    let mut rt = single_page_zoomed_in();
    let (first, _) = find(&rt, 0, "template");
    let (x, y) = over_glyph(&rt, 0, first, 0.0);
    // 167 %, 200 %, 240 %: the page stays wider than the view, so nothing centers it.
    for dy in [-120.0, 120.0, 120.0] {
        ctrl_wheel(&mut rt, x, y, dy);
        settle(&mut rt);
        let (x2, y2) = over_glyph(&rt, 0, first, 0.0);
        assert!(
            (x2 - x).abs() < 1.5 && (y2 - y).abs() < 1.5,
            "the word stays under the pointer at zoom {}: ({x}, {y}) -> ({x2}, {y2})",
            rt.state.zoom
        );
    }
}

// -- Links ----------------------------------------------------------------------------------------

/// The fixture's links on page 1 (see `make_fixture.rs`): to the second page (`/Fit`), to the
/// third page 92 points from its top and 72 from its left (`/XYZ`), and to the second page 92
/// points from its top (`/FitH`).
const TO_PAGE_2: usize = 0;
const TO_LAST_LINE: usize = 1;
const TO_PAGE_2_AT_92: usize = 2;
/// To a named destination: page 3's title, 56 points down it.
const TO_CONCLUSIONS: usize = 3;
/// To page 2, by name, over the end of one line and the start of the next.
const ACROSS_TWO_LINES: usize = 4;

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

#[test]
fn a_click_on_a_link_to_a_page_lands_at_its_top_with_the_zoom_unchanged() {
    let mut rt = app();
    let zoom = rt.state.zoom;
    click_link(&mut rt, TO_PAGE_2);
    assert!(below_view_top(&rt, 1, 0.0).abs() < 1.0, "page 2's top at the view's top: {}", below_view_top(&rt, 1, 0.0));
    assert_eq!(rt.state.zoom, zoom);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3");
}

#[test]
fn where_links_overlap_the_one_later_in_annotation_order_takes_the_click() {
    // Over the link to page 2, one to page 3 that the page draws later, so on top. Its element
    // goes under the first link's, as a comment's will under a link drawn after it: the hit
    // test, not the stacking of elements, decides.
    let mut rt = app();
    let links = &mut rt.state.doc.as_mut().unwrap().pages[0].links;
    let on_top = pdfcore::Link {
        action: pdfcore::Action::Jump(pdfcore::Destination { page: 2, left: None, top: None }),
        order: links.iter().map(|l| l.order).max().unwrap() + 1,
        ..links[TO_PAGE_2].clone()
    };
    links.insert(0, on_top);
    settle(&mut rt);
    click_link(&mut rt, TO_PAGE_2 + 1);
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3");
}

/// Zoomed to 200 % (wider than the window), page 1's links in view, and the view `right` points
/// right of the document's left edge; the Select tool.
fn zoomed_with_the_links_in_view(right: f32) -> Runtime<State> {
    let mut rt = app();
    for _ in 0..3 {
        command(&mut rt, '=');
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    assert_eq!(rt.state.zoom, 2.0);
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    drag(&mut rt, mid, &[(mid.0 + 50000.0, mid.1 + 50000.0)]);
    // The links are 361 points down page 1, which is 20 points down the document.
    drag(&mut rt, mid, &[(mid.0 - right, mid.1 - 400.0)]);
    type_key(&mut rt, "v", Mods::default());
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get(), [right, 400.0]);
    rt
}

#[test]
fn a_link_to_a_place_lands_its_top_at_the_view_top_and_keeps_a_left_edge_in_view() {
    // Page 3's left edge is 20 points right of the document's; the place is 72 points into it.
    let mut rt = zoomed_with_the_links_in_view(0.0);
    click_link(&mut rt, TO_LAST_LINE);
    assert!(
        below_view_top(&rt, 2, 92.0).abs() < 1.0,
        "92 points down page 3 at the view's top: {}",
        below_view_top(&rt, 2, 92.0)
    );
    assert_eq!(rt.state.scroll.get()[0], 0.0, "the place's left edge was in view: no sideways move");
    assert_eq!(rt.state.zoom, 2.0);
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3");
}

#[test]
fn a_link_to_a_place_off_to_the_side_moves_the_view_just_to_its_left_edge() {
    let mut rt = zoomed_with_the_links_in_view(400.0);
    let at = over_link(&rt, TO_LAST_LINE, 0.9);
    click(&mut rt, at, 1);
    settle(&mut rt);
    let left = drawn(&rt, 2)[0] + 72.0 * rt.state.zoom - rect(&rt, "viewport")[0];
    assert!(left.abs() < 1.0, "the place's left edge at the view's left: {left}");
    assert!(below_view_top(&rt, 2, 92.0).abs() < 1.0);
}

#[test]
fn a_link_to_a_named_destination_lands_where_the_name_leads() {
    let mut rt = zoomed_with_the_links_in_view(0.0);
    click_link(&mut rt, TO_CONCLUSIONS);
    assert!(
        below_view_top(&rt, 2, 56.0).abs() < 1.0,
        "56 points down page 3 at the view's top: {}",
        below_view_top(&rt, 2, 56.0)
    );
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3");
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

#[test]
fn a_link_across_two_lines_is_a_link_only_on_its_words() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "a link that runs over");
    let line1 = over_glyph(&rt, 0, first + 2, 0.5);
    let (first, _) = find(&rt, 0, "two lines");
    let line2 = over_glyph(&rt, 0, first + 1, 0.5);
    let (first, _) = find(&rt, 0, "Plain words first");
    let before = over_glyph(&rt, 0, first + 1, 0.5);
    // Under the first line's link words, above the second line's plain ones: page 1's link
    // quads end 435 points down and start again at 440.
    let line1_x = link_quad(&rt, ACROSS_TWO_LINES, 0).center().x;
    let gap = over_page(&rt, 0, line1_x as f32, 437.5);

    assert_eq!(cursor_at(&mut rt, line1), Cursor::Pointer, "the first line's link words");
    assert_eq!(cursor_at(&mut rt, line2), Cursor::Pointer, "the second line's");
    assert_eq!(cursor_at(&mut rt, before), Cursor::Text, "the first line's words before the link");
    assert_eq!(cursor_at(&mut rt, gap), Cursor::Default, "between the lines: the arrow, as off text and links");
    assert_eq!(tooltip_at(&mut rt, gap), None, "no tooltip between the lines");
    assert_eq!(tooltip_at(&mut rt, line2).as_deref(), Some("Page 2"), "the second line's tooltip");

    let scroll = rt.state.scroll.get();
    for at in [gap, before] {
        click(&mut rt, at, 1);
        settle(&mut rt);
        assert_eq!(rt.state.scroll.get(), scroll, "a click off the words follows nothing");
    }
    rt.pointer_move(line2.0, line2.1);
    rt.frame(1.0 / 60.0);
    click(&mut rt, line2, 1);
    settle(&mut rt);
    assert!(below_view_top(&rt, 1, 0.0).abs() < 1.0, "the second line follows it: {}", below_view_top(&rt, 1, 0.0));
}

#[test]
fn links_the_viewer_doesnt_follow_look_and_act_like_plain_page() {
    // Into another file, starting a program, and to a name the document doesn't have.
    let mut rt = app();
    for words in ["A link to another file.", "A link that starts a program.", "A link to a place that isn't there."] {
        let (first, _) = find(&rt, 0, words);
        let at = over_glyph(&rt, 0, first + 3, 0.5);
        assert_eq!(cursor_at(&mut rt, at), Cursor::Text, "{words}: the I-beam, as over other words");
        assert_eq!(tooltip_at(&mut rt, at), None, "{words}: no tooltip");
        let scroll = rt.state.scroll.get();
        click(&mut rt, at, 1);
        settle(&mut rt);
        assert_eq!(rt.state.scroll.get(), scroll, "{words}: a click goes nowhere");
    }
}

#[test]
fn in_single_page_a_link_turns_to_its_page() {
    let mut rt = single_page();
    click_link(&mut rt, TO_PAGE_2_AT_92);
    assert_eq!(shown_page(&rt), 1);
}

#[test]
fn in_single_page_zoomed_in_a_link_with_the_hand_tool_lands_at_its_place() {
    let mut rt = single_page_zoomed_in();
    assert_eq!(rt.state.tool, Tool::Hand);
    // Page 1's links in view: 361 points down the page, which is 20 points down the document.
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    drag(&mut rt, mid, &[(mid.0 + 50000.0, mid.1 + 50000.0)]);
    drag(&mut rt, mid, &[(mid.0, mid.1 - 400.0)]);
    settle(&mut rt);
    click_link(&mut rt, TO_LAST_LINE);
    assert_eq!(shown_page(&rt), 2);
    assert!(
        below_view_top(&rt, 2, 92.0).abs() < 1.0,
        "92 points down page 3 at the view's top: {}",
        below_view_top(&rt, 2, 92.0)
    );
    assert_eq!(rt.state.zoom, 2.0);
}

#[test]
fn a_select_drag_that_starts_on_a_link_selects_its_words_and_follows_nothing() {
    let mut rt = app();
    let (first, n) = find(&rt, 0, "Go to the second page.");
    let from = over_glyph(&rt, 0, first, 0.1);
    let to = over_glyph(&rt, 0, first + n - 1, 0.9);
    let scroll = rt.state.scroll.get();
    drag(&mut rt, from, &[((from.0 + to.0) / 2.0, to.1), to]);
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get(), scroll, "no jump");
    assert_eq!(copied(&mut rt), "Go to the second page.");
}

#[test]
fn a_hand_drag_that_starts_on_a_link_pans() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    let before = drawn(&rt, 0);
    let from = over_link(&rt, TO_PAGE_2, 0.5);
    drag(&mut rt, from, &[(from.0, from.1 - 50.0), (from.0, from.1 - 200.0)]);
    settle(&mut rt);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 200.0)).abs() < 0.5, "page moved up with the pointer: {before:?} -> {after:?}");
}

#[test]
fn a_middle_drag_on_a_link_pans() {
    let mut rt = app();
    let before = drawn(&rt, 0);
    let from = over_link(&rt, TO_PAGE_2, 0.5);
    middle_drag(&mut rt, from, &[(from.0, from.1 - 50.0), (from.0, from.1 - 200.0)]);
    settle(&mut rt);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 200.0)).abs() < 0.5, "page moved up with the pointer: {before:?} -> {after:?}");
}

#[test]
fn a_middle_click_or_a_right_click_on_a_link_does_nothing() {
    let mut rt = app();
    let at = over_link(&rt, TO_PAGE_2, 0.5);
    let scroll = rt.state.scroll.get();
    middle_drag(&mut rt, at, &[]);
    rt.button_down(at.0, at.1, PointerButton::Secondary);
    rt.button_up(at.0, at.1, PointerButton::Secondary);
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get(), scroll);
}

#[test]
fn following_a_link_keeps_the_selection_with_either_tool_and_with_ctrl() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "template");
    let word = over_glyph(&rt, 0, first + 2, 0.5);
    click(&mut rt, word, 2);
    for (tool, mods) in
        [("v", Mods::default()), ("h", Mods::default()), ("v", Mods { ctrl: true, cmd: true, ..Mods::default() })]
    {
        type_key(&mut rt, tool, Mods::default());
        rt.physical_input(rune::PhysicalInput::Modifiers(mods));
        click_link(&mut rt, TO_PAGE_2);
        rt.physical_input(rune::PhysicalInput::Modifiers(Mods::default()));
        assert!(below_view_top(&rt, 1, 0.0).abs() < 1.0, "followed with {tool}, {mods:?}");
        assert_eq!(copied(&mut rt), "template", "with {tool}, {mods:?}");
        key(&mut rt, Key::Home);
        settle(&mut rt);
    }
}

#[test]
fn the_pointing_hand_shows_over_links_with_either_tool_ahead_of_the_i_beam() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "Go to the second page.");
    let on_words = over_glyph(&rt, 0, first + 1, 0.5);
    let (first, _) = find(&rt, 0, "first column");
    let elsewhere = over_glyph(&rt, 0, first + 1, 0.5);
    assert_eq!(cursor_at(&mut rt, on_words), Cursor::Pointer, "Select tool, on the link's words");
    assert_eq!(cursor_at(&mut rt, elsewhere), Cursor::Text, "Select tool, other words");
    // The link's area reaches past its words, onto blank paper.
    let past_words = over_link(&rt, TO_PAGE_2, 0.97);
    assert_eq!(cursor_at(&mut rt, past_words), Cursor::Pointer, "Select tool, past the words");
    type_key(&mut rt, "h", Mods::default());
    assert_eq!(cursor_at(&mut rt, on_words), Cursor::Pointer, "Hand tool");
    assert_eq!(cursor_at(&mut rt, elsewhere), Cursor::Grab, "Hand tool, elsewhere");
}

#[test]
fn no_pointing_hand_while_a_drag_or_a_pan_passes_over_a_link() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "The left column ends with this line.");
    let from = over_glyph(&rt, 0, first, 0.5);
    let link = over_link(&rt, TO_PAGE_2, 0.5);
    rt.pointer_move(from.0, from.1);
    rt.pointer_down(from.0, from.1);
    assert_eq!(cursor_at(&mut rt, link), Cursor::Text, "selecting");
    rt.pointer_up(link.0, link.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Pointer, "after the release");

    type_key(&mut rt, "h", Mods::default());
    let link = over_link(&rt, TO_PAGE_2, 0.5);
    rt.pointer_move(link.0, link.1);
    rt.pointer_down(link.0, link.1);
    assert_eq!(cursor_at(&mut rt, (link.0, link.1 - 30.0)), Cursor::Grabbing, "panning from the link");
    let over_again = over_link(&rt, TO_PAGE_2, 0.5);
    assert_eq!(cursor_at(&mut rt, over_again), Cursor::Grabbing, "panning back over it");
    rt.pointer_up(over_again.0, over_again.1);
    rt.frame(1.0 / 60.0);
}

#[test]
fn resting_on_a_link_shows_the_page_it_leads_to() {
    let mut rt = app();
    for (k, tip) in [(TO_PAGE_2, "Page 2"), (TO_LAST_LINE, "Page 3")] {
        let at = over_link(&rt, k, 0.5);
        rt.pointer_move(at.0, at.1);
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.help_tooltip().map(|(text, _)| text), Some(tip), "resting on link {k}");
    }
}

#[test]
fn assistive_tech_sees_links_named_by_their_page_and_can_follow_them() {
    let mut rt = app();
    let tree = rt.accessibility_tree();
    let links: Vec<_> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == rune::accesskit::Role::Link)
        .map(|(_, n)| n.label().unwrap_or_default().to_string())
        .collect();
    // The link across two lines once; the links the viewer doesn't follow not at all; web
    // links by their address.
    let want = [
        "Link to page 2",
        "Link to page 3",
        "Link to page 2",
        "Link to page 3",
        "Link to page 2",
        WEB_ADDRESS,
        "mailto:someone@example.com",
        "Link to page 1",
    ];
    assert_eq!(links, want, "page 1's, then page 3's");
    assert!(rt.accessibility_action("link0-0-0", rune::accesskit::Action::Click, None));
    settle(&mut rt);
    assert!(below_view_top(&rt, 1, 0.0).abs() < 1.0, "followed: {}", below_view_top(&rt, 1, 0.0));
}

#[test]
fn a_press_on_a_link_canceled_with_esc_follows_nothing_and_assistive_tech_still_can() {
    let mut rt = app();
    let at = over_link(&rt, TO_PAGE_2, 0.5);
    let scroll = rt.state.scroll.get();
    rt.pointer_move(at.0, at.1);
    rt.pointer_down(at.0, at.1);
    rt.frame(1.0 / 60.0);
    rt.physical_input(rune::PhysicalInput::Key {
        key: rune::PhysicalKeyCode::Escape,
        mods: Mods::default(),
        pressed: true,
        repeat: false,
        text: None,
        consumed_mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    rt.pointer_up(at.0, at.1);
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get(), scroll, "canceled: no jump");
    assert!(rt.accessibility_action("link0-0-0", rune::accesskit::Action::Click, None));
    settle(&mut rt);
    assert!(below_view_top(&rt, 1, 0.0).abs() < 1.0, "assistive tech follows it: {}", below_view_top(&rt, 1, 0.0));
}

#[test]
fn in_single_page_a_drag_from_a_link_selects_and_the_pointing_hand_shows_over_it() {
    let mut rt = single_page();
    let (first, n) = find(&rt, 0, "Go to the second page.");
    let from = over_glyph(&rt, 0, first, 0.1);
    let to = over_glyph(&rt, 0, first + n - 1, 0.9);
    assert_eq!(cursor_at(&mut rt, from), Cursor::Pointer);
    drag(&mut rt, from, &[((from.0 + to.0) / 2.0, to.1), to]);
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 0, "no page turn");
    assert_eq!(copied(&mut rt), "Go to the second page.");
}

#[test]
fn a_link_on_a_page_turned_sideways_lands_on_its_page() {
    let mut rt = app();
    key(&mut rt, Key::End);
    settle(&mut rt);
    let (first, _) = find(&rt, 2, "Back to the first page.");
    let at = over_glyph(&rt, 2, first + 2, 0.5);
    assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer);
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert!(below_view_top(&rt, 0, 0.0).abs() < 1.0, "page 1's top at the view's top: {}", below_view_top(&rt, 0, 0.0));
    assert_eq!(shown_text(&rt, "pageno"), "1 / 3");
}

#[test]
fn on_a_page_turned_sideways_a_double_click_selects_a_word() {
    let mut rt = app();
    key(&mut rt, Key::End);
    settle(&mut rt);
    let (first, _) = find(&rt, 2, "Conclusions");
    let word = over_glyph(&rt, 2, first + 3, 0.5);
    click(&mut rt, word, 2);
    assert_eq!(copied(&mut rt), "Conclusions");
}

// -- Web links ------------------------------------------------------------------------------------

/// Page 1's link to a web address, and to an email address (see `make_fixture.rs`).
const TO_THE_WEB: usize = 5;
const TO_AN_EMAIL_ADDRESS: usize = 6;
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

// -- Failed web links -----------------------------------------------------------------------------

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

// -- History: Back and Forward -------------------------------------------------------------------

fn alt(rt: &mut Runtime<State>, k: Key) {
    rt.key(KeyEvent { key: k, mods: Mods { alt: true, ..Mods::default() } });
    settle(rt);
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

#[test]
fn alt_left_goes_back_to_exactly_where_a_link_was_followed_and_alt_right_forward_again() {
    let mut rt = scrolled_in();
    let before = rt.state.scroll.get();
    click_link(&mut rt, TO_PAGE_2);
    let after = rt.state.scroll.get();
    assert_ne!(after, before);
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), before, "back");
    assert_eq!(shown_text(&rt, "pageno"), "1 / 3", "and not a page turn");
    alt(&mut rt, Key::Right);
    assert_eq!(rt.state.scroll.get(), after, "forward");
}

#[test]
fn home_and_end_are_remembered_and_back_returns_from_where_the_reader_scrolled_to() {
    let mut rt = scrolled_in();
    let start = rt.state.scroll.get();
    key(&mut rt, Key::End);
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3");
    // Scrolling after the jump isn't remembered: Back goes to where End left from.
    key(&mut rt, Key::Up);
    settle(&mut rt);
    let scrolled = rt.state.scroll.get();
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), start, "back to before End");
    // ...and Forward to where Back left from, not where End landed.
    alt(&mut rt, Key::Right);
    assert_eq!(rt.state.scroll.get(), scrolled, "forward to where it was scrolled to");
    key(&mut rt, Key::Home);
    settle(&mut rt);
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), scrolled, "Home is remembered too");
}

#[test]
fn scrolling_and_page_turns_are_not_remembered() {
    let mut rt = app();
    let start = rt.state.scroll.get();
    for k in [Key::Right, Key::PageDown, Key::Down, Key::Left] {
        key(&mut rt, k);
        settle(&mut rt);
    }
    wheel_settled(&mut rt, -NOTCH);
    click_on(&mut rt, "next");
    settle(&mut rt);
    let here = rt.state.scroll.get();
    assert_ne!(here, start);
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), here, "nothing to go back to");
}

#[test]
fn a_jump_to_where_the_view_already_is_adds_nothing() {
    let mut rt = scrolled_in();
    for _ in 0..2 {
        key(&mut rt, Key::Home);
        settle(&mut rt);
    }
    // One step back: to where the first Home left; the second landed where it was.
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get()[1], 300.0);
    assert!(!rt.state.per_doc.history.can_go_back());
}

#[test]
fn a_new_jump_after_back_drops_the_way_forward() {
    let mut rt = scrolled_in();
    click_link(&mut rt, TO_PAGE_2);
    alt(&mut rt, Key::Left);
    assert!(rt.state.per_doc.history.can_go_forward());
    key(&mut rt, Key::End);
    settle(&mut rt);
    assert!(!rt.state.per_doc.history.can_go_forward());
}

#[test]
fn back_remembers_the_last_100_jumps() {
    // 101 jumps: End, Home, End, ... The first left from 300 points down, the others from page
    // 1's or page 3's top.
    let mut rt = scrolled_in();
    for i in 0..101 {
        key(&mut rt, if i % 2 == 0 { Key::End } else { Key::Home });
        rt.frame(1.0 / 60.0);
    }
    let mut steps = 0;
    while rt.state.per_doc.history.can_go_back() {
        alt(&mut rt, Key::Left);
        steps += 1;
        assert!(steps <= 100, "more than 100 steps back");
    }
    assert_eq!(steps, 100);
    assert_ne!(rt.state.scroll.get()[1], 300.0, "the oldest place was dropped");
}

#[test]
fn back_returns_to_the_same_page_point_after_a_zoom_or_a_view_mode_change() {
    let mut rt = scrolled_in();
    // The page point at the view's top: 300 points of document, less the margin, at the zoom.
    let y = (300.0 - rt.state.layout().unwrap().rects[0][1]) / rt.state.zoom;
    click_link(&mut rt, TO_LAST_LINE);
    command(&mut rt, '=');
    settle(&mut rt);
    alt(&mut rt, Key::Left);
    assert!(below_view_top(&rt, 0, y).abs() < 1.0, "page 1's point {y} at the top: {}", below_view_top(&rt, 0, y));

    click_link(&mut rt, TO_LAST_LINE);
    // Single page opens at Fit page, where the page has nothing to scroll; zoomed in, it does.
    click_on(&mut rt, "singlepage");
    for _ in 0..4 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    alt(&mut rt, Key::Left);
    assert_eq!(shown_page(&rt), 0, "Single page turns back to page 1");
    assert!(below_view_top(&rt, 0, y).abs() < 1.0, "page 1's point {y} at the top: {}", below_view_top(&rt, 0, y));
}

#[test]
fn opening_a_document_starts_the_history_empty() {
    let mut rt = scrolled_in();
    click_link(&mut rt, TO_PAGE_2);
    assert!(rt.state.per_doc.history.can_go_back());
    rt.state.open(Path::new(SAMPLE), None);
    settle(&mut rt);
    assert!(!rt.state.per_doc.history.can_go_back());
}

#[test]
fn in_single_page_back_turns_to_the_page_a_link_left() {
    let mut rt = single_page();
    click_link(&mut rt, TO_PAGE_2_AT_92);
    assert_eq!(shown_page(&rt), 1);
    alt(&mut rt, Key::Left);
    assert_eq!(shown_page(&rt), 0);
    alt(&mut rt, Key::Right);
    assert_eq!(shown_page(&rt), 1);
}

/// A press and release of mouse button `button` at window point `at`.
fn mouse_button(rt: &mut Runtime<State>, at: (f32, f32), button: PointerButton) {
    rt.pointer_move(at.0, at.1);
    rt.button_down(at.0, at.1, button);
    rt.button_up(at.0, at.1, button);
    settle(rt);
}

#[test]
fn the_mouse_back_and_forward_buttons_work_anywhere_in_the_window() {
    let mut rt = scrolled_in();
    let before = rt.state.scroll.get();
    click_link(&mut rt, TO_PAGE_2);
    let after = rt.state.scroll.get();
    let v = rect(&rt, "viewport");
    let on_page = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    // The toolbar's empty stretch, which takes no press.
    let n = rect(&rt, "spacer");
    let on_toolbar = (n[0] + n[2] / 2.0, n[1] + n[3] / 2.0);
    mouse_button(&mut rt, on_page, PointerButton::Back);
    assert_eq!(rt.state.scroll.get(), before, "back, over the page");
    mouse_button(&mut rt, on_toolbar, PointerButton::Forward);
    assert_eq!(rt.state.scroll.get(), after, "forward, over the toolbar");
    let (r, zoom) = (rect(&rt, "zoomin"), rt.state.zoom);
    mouse_button(&mut rt, (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0), PointerButton::Back);
    assert_eq!(rt.state.scroll.get(), before, "back, over a toolbar button");
    assert_eq!(rt.state.zoom, zoom, "which it didn't press");
    alt(&mut rt, Key::Right);
    // Over a link, whose element takes the middle button only.
    let (first, _) = find(&rt, 1, "Selections can continue");
    let on_text = over_glyph(&rt, 1, first, 0.5);
    mouse_button(&mut rt, on_text, PointerButton::Back);
    assert_eq!(rt.state.scroll.get(), before, "back, over text");
}

/// Toolbar button `key` as assistive technology reads it: its name, and whether it's disabled.
fn history_button(rt: &Runtime<State>, key: &str) -> (String, bool) {
    let tree = rt.accessibility_tree();
    let (_, n) =
        tree.nodes.iter().find(|(_, n)| n.author_id() == Some(key)).unwrap_or_else(|| panic!("{key} in the tree"));
    (n.label().unwrap_or_default().to_string(), n.is_disabled())
}

#[test]
fn the_back_and_forward_buttons_sit_before_the_page_buttons_and_are_disabled_with_nowhere_to_go() {
    let mut rt = scrolled_in();
    let x = |rt: &Runtime<State>, key: &str| rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0[0];
    assert!(x(&rt, "back") < x(&rt, "forward") && x(&rt, "forward") < x(&rt, "prev"), "Back, Forward, then ‹");
    assert_eq!(history_button(&rt, "back"), ("Back (Alt+Left)".to_string(), true));
    assert_eq!(history_button(&rt, "forward"), ("Forward (Alt+Right)".to_string(), true));
    click_on(&mut rt, "back");
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get()[1], 300.0, "a disabled Back does nothing");

    click_link(&mut rt, TO_PAGE_2);
    let after = rt.state.scroll.get();
    assert!(!history_button(&rt, "back").1, "Back enabled after a jump");
    click_on(&mut rt, "back");
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get()[1], 300.0, "Back went back");
    assert!(history_button(&rt, "back").1 && !history_button(&rt, "forward").1);
    click_on(&mut rt, "forward");
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get(), after, "Forward went forward");
}

#[test]
fn the_back_and_forward_buttons_name_their_keys_in_their_tooltips() {
    let mut rt = app();
    for (key, tip) in [("back", "Back (Alt+Left)"), ("forward", "Forward (Alt+Right)")] {
        let r = rect(&rt, key);
        assert_eq!(tooltip_at(&mut rt, (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)).as_deref(), Some(tip));
    }
}

#[test]
fn without_a_document_there_are_no_back_and_forward_buttons() {
    let rt = empty_app();
    assert!(rt.elements().iter().all(|e| !matches!(e.key.as_deref(), Some("back" | "forward"))));
}

#[test]
fn once_back_is_disabled_the_keys_still_reach_the_document() {
    let mut rt = scrolled_in();
    click_link(&mut rt, TO_PAGE_2);
    click_on(&mut rt, "back");
    settle(&mut rt);
    assert!(history_button(&rt, "back").1, "disabled");
    alt(&mut rt, Key::Right);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3", "Alt+Right goes forward");
    key(&mut rt, Key::Right);
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3", "Right turns the page");
}

// -- Outline sidebar ------------------------------------------------------------------------------

/// Made by `make_fixture` too: one page, a one-entry outline, and `/PageMode /UseOutlines`.
pub(super) const OUTLINE_OPEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-outline-open.pdf");

/// The fixture's outline as it starts: the second page's entry is closed.
const STARTING_ROWS: [&str; 6] =
    ["Viewer Test Document", "1 Introduction", "2 Second Page", "Appendix", "3 Conclusions", WEB_ENTRY];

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
    Some((n.toggled() == Some(rune::accesskit::Toggled::True), n.is_disabled()))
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
        .find(|(_, n)| n.role() == rune::accesskit::Role::RadioButton && n.label() == Some(name))
        .unwrap_or_else(|| panic!("the {name} segment"));
    (n.is_disabled(), n.description().map(str::to_string))
}

/// The tooltip that shows after resting on the middle of the element keyed `key`.
fn tooltip_over(rt: &mut Runtime<State>, key: &str) -> Option<String> {
    let [x, y, w, h] = rt.presented(key).unwrap_or_else(|| panic!("{key} shows")).0;
    comments::tooltip_at(rt, (x + w / 2.0, y + h / 2.0))
}

/// Opens the sidebar on its Outline tab.
fn open_outline(rt: &mut Runtime<State>) {
    open_sidebar(rt);
    choose_tab(rt, "Outline");
    assert!(overlay(rt, "outline").is_some(), "the outline shows");
}

/// The tree's rows, top to bottom: the titles of the entries that show.
fn tree_rows(rt: &Runtime<State>) -> Vec<String> {
    let (_, inside) = overlay(rt, "outline").expect("the tree");
    inside.into_iter().filter(|e| e.role == "treeitem").map(|e| e.label.unwrap_or_default()).collect()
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

/// Clicks the triangle of the entry titled `title`.
fn click_triangle(rt: &mut Runtime<State>, title: &str) {
    let row = tree_row(rt, title);
    let inside = format!("{}/", row.path);
    let toggle = rt
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&inside) && e.key.as_deref() == Some("toggle"))
        .expect("a triangle");
    // Every row has a "toggle" to ask `presented` for, so this goes by the layout's rect: it's
    // where it's drawn while its row is drawn where it's laid out.
    assert_eq!(drawn_row(rt, title), row.rect, "the row has settled");
    let [x, y, w, h] = toggle.rect;
    click(rt, (x + w / 2.0, y + h / 2.0), 1);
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

#[test]
fn the_sidebar_is_hidden_when_a_document_opens_and_the_button_and_f9_show_and_hide_it() {
    let mut rt = app();
    assert!(!sidebar_shown(&rt));
    assert_eq!(sidebar_button(&rt), Some((false, false)));
    open_outline(&mut rt);
    assert_eq!(sidebar_button(&rt), Some((true, false)), "pressed while it shows");
    let [x, _, w, _] = rt.presented("sidebar-pane").unwrap().0;
    assert_eq!((x, w), (0.0, 240.0), "on the left, 240 points wide");
    assert!(rt.presented("viewport").unwrap().0[0] >= 240.0, "the pages to its right");
    click_on(&mut rt, "sidebar");
    settle(&mut rt);
    assert!(!sidebar_shown(&rt));
    press_key(&mut rt, Key::Function(9));
    assert!(sidebar_shown(&rt), "F9 shows it");
    press_key(&mut rt, Key::Function(9));
    assert!(!sidebar_shown(&rt), "and hides it");
}

#[test]
fn the_sidebar_button_comes_first_and_names_its_key() {
    let mut rt = app();
    let (sidebar, open) = (rt.presented("sidebar").unwrap().0, rt.presented("open").unwrap().0);
    assert!(sidebar[0] < open[0], "before Open…");
    assert_eq!(
        tooltip_at(&mut rt, (sidebar[0] + sidebar[2] / 2.0, sidebar[1] + sidebar[3] / 2.0)).as_deref(),
        Some("Sidebar (F9)")
    );
    assert_eq!(tool_button(&rt, "sidebar").map(|b| b.0).as_deref(), Some("Sidebar (F9)"));
}

#[test]
fn fit_width_follows_the_space_beside_the_sidebar() {
    let mut rt = app();
    let zoom = rt.state.zoom;
    open_outline(&mut rt);
    assert!(rt.state.zoom < zoom, "narrower: {} < {zoom}", rt.state.zoom);
    let page = drawn(&rt, 0);
    assert!(page[0] > 240.0, "the page right of the sidebar: {page:?}");
    press_key(&mut rt, Key::Function(9));
    assert_eq!(rt.state.zoom, zoom, "wide again");
}

#[test]
fn the_outline_starts_with_its_entries_open_or_closed_as_the_document_says() {
    let mut rt = app();
    open_outline(&mut rt);
    assert_eq!(tree_rows(&rt), STARTING_ROWS);
}

#[test]
fn a_click_on_a_title_jumps_to_its_place_and_leaves_it_open_or_closed() {
    let mut rt = app();
    open_outline(&mut rt);
    click_entry(&mut rt, "3 Conclusions");
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3");
    // Where the page's link to the same named place lands (page 3 is near the end, so the view
    // may stop short of its title).
    let landed = rt.state.scroll.get();
    press_key(&mut rt, Key::Escape);
    press_key(&mut rt, Key::Home);
    click_link(&mut rt, TO_CONCLUSIONS);
    assert_eq!(rt.state.scroll.get(), landed);
    click_entry(&mut rt, "1 Introduction");
    assert!(
        below_view_top(&rt, 0, 176.0).abs() < 1.0,
        "the heading at the view's top: {}",
        below_view_top(&rt, 0, 176.0)
    );
    click_entry(&mut rt, "Viewer Test Document");
    assert_eq!(tree_rows(&rt), STARTING_ROWS, "a click on a title doesn't close its entry");
    assert_eq!(shown_text(&rt, "pageno"), "1 / 3");
}

#[test]
fn a_click_on_a_triangle_opens_or_closes_its_entry_without_jumping() {
    let mut rt = app();
    open_outline(&mut rt);
    let scroll = rt.state.scroll.get();
    click_triangle(&mut rt, "2 Second Page");
    assert_eq!(tree_rows(&rt)[3], "Copying across pages keeps the order the pages come in");
    click_triangle(&mut rt, "Viewer Test Document");
    assert_eq!(
        tree_rows(&rt),
        [
            "Viewer Test Document",
            "2 Second Page",
            "Copying across pages keeps the order the pages come in",
            "Appendix",
            "3 Conclusions",
            WEB_ENTRY
        ]
    );
    assert_eq!(rt.state.scroll.get(), scroll, "no jump");
}

/// (Its dimmed title is checked by eye: the runtime doesn't report text colors.)
#[test]
fn an_entry_that_leads_nowhere_only_selects() {
    let mut rt = app();
    open_outline(&mut rt);
    let scroll = rt.state.scroll.get();
    click_entry(&mut rt, "Appendix");
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("2"), "selected");
    assert_eq!(rt.state.scroll.get(), scroll, "no jump");
    assert!(!rt.state.per_doc.history.can_go_back());
}

#[test]
fn a_title_that_doesnt_fit_ends_in_an_ellipsis_with_the_whole_title_as_its_tooltip() {
    let mut rt = app();
    open_outline(&mut rt);
    click_triangle(&mut rt, "2 Second Page");
    let title = "Copying across pages keeps the order the pages come in";
    let [x, _, w, h] = drawn_row(&rt, title);
    assert!(x + w <= 240.0, "one line inside the sidebar");
    assert_eq!(h, 24.0, "one line");
    let at = over_title(&rt, title);
    assert_eq!(tooltip_at(&mut rt, at).as_deref(), Some(title));
    let at = over_title(&rt, "Appendix");
    assert_eq!(tooltip_at(&mut rt, at), None, "a title that fits has none");
}

#[test]
fn up_and_down_move_through_the_tree_and_jump_and_one_back_returns_to_before_the_browse() {
    let mut rt = scrolled_in();
    open_outline(&mut rt);
    let before = rt.state.scroll.get();
    click_entry(&mut rt, "Viewer Test Document");
    press_key(&mut rt, Key::Down);
    assert!(below_view_top(&rt, 0, 176.0).abs() < 1.0, "1 Introduction");
    press_key(&mut rt, Key::Down);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3", "2 Second Page");
    press_key(&mut rt, Key::Down);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3", "Appendix leads nowhere");
    press_key(&mut rt, Key::Down);
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3", "3 Conclusions");
    let browsed = rt.state.scroll.get();
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), before, "one Back to before the browse");
    assert!(!rt.state.per_doc.history.can_go_back());
    alt(&mut rt, Key::Right);
    assert_eq!(rt.state.scroll.get(), browsed);
}

#[test]
fn a_scroll_between_two_tree_jumps_makes_them_two_jumps() {
    let mut rt = app();
    open_outline(&mut rt);
    let start = rt.state.scroll.get();
    click_entry(&mut rt, "2 Second Page");
    press_key(&mut rt, Key::Escape);
    press_key(&mut rt, Key::Down);
    let scrolled = rt.state.scroll.get();
    click_entry(&mut rt, "3 Conclusions");
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), scrolled);
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), start);
}

#[test]
fn a_tree_jump_after_another_jump_is_a_jump_of_its_own() {
    let mut rt = app();
    open_outline(&mut rt);
    click_entry(&mut rt, "2 Second Page");
    let second = rt.state.scroll.get();
    // Home, a jump that isn't the tree's.
    press_key(&mut rt, Key::Escape);
    press_key(&mut rt, Key::Home);
    click_entry(&mut rt, "3 Conclusions");
    alt(&mut rt, Key::Left);
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), second);
}

#[test]
fn right_and_left_open_and_close_entries_and_home_end_and_typing_move_far() {
    let mut rt = app();
    open_outline(&mut rt);
    click_entry(&mut rt, "2 Second Page");
    press_key(&mut rt, Key::Right);
    assert_eq!(tree_rows(&rt).len(), 7, "opened");
    press_key(&mut rt, Key::Left);
    assert_eq!(tree_rows(&rt), STARTING_ROWS, "closed");
    press_key(&mut rt, Key::End);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("2.1"), "End: the last entry");
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3", "a web address: no jump");
    assert!(!dialog_open(&rt), "and no asking");
    press_key(&mut rt, Key::Home);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("0"), "Home: the first entry");
    type_key(&mut rt, "1", Mods::default());
    settle(&mut rt);
    assert!(below_view_top(&rt, 0, 176.0).abs() < 1.0, "typing 1 goes to 1 Introduction");
}

#[test]
fn page_down_and_page_up_move_by_a_screen_of_rows() {
    // A window short enough for three rows under the switcher: a screen is two of them.
    let mut s = new_state(true);
    s.open(Path::new(SAMPLE), None);
    let mut rt = Runtime::new(s, view, (WINDOW.0, 172.0), Env { system_dark: true, scale: 2.0 });
    rt.poll = Some(poll);
    rt.on_key = Some(on_key);
    setup(&mut rt.state, Arc::new(|| {}));
    settle(&mut rt);
    open_outline(&mut rt);
    click_entry(&mut rt, "Viewer Test Document");
    press_key(&mut rt, Key::PageDown);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("1"), "2 Second Page, two rows down");
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3", "and jumped there");
    press_key(&mut rt, Key::PageDown);
    press_key(&mut rt, Key::PageDown);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("2.1"), "no further than the last row");
    assert!(!dialog_open(&rt), "the web address there doesn't ask");
    press_key(&mut rt, Key::PageUp);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("2"));
}

#[test]
fn the_tree_keeps_the_keys_until_esc() {
    let mut rt = app();
    open_outline(&mut rt);
    click_entry(&mut rt, "Viewer Test Document");
    let scroll = rt.state.scroll.get();
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("0.0"), "Down moves in the tree");
    type_key(&mut rt, "h", Mods::default());
    assert_eq!(rt.state.tool, Tool::Select, "tool keys pause in the tree");
    press_key(&mut rt, Key::Escape);
    let landed = rt.state.scroll.get();
    assert_ne!(landed, scroll);
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("0.0"), "the tree has let go");
    assert!(rt.state.scroll.get()[1] > landed[1], "Down scrolls the document");
    type_key(&mut rt, "h", Mods::default());
    assert_eq!(rt.state.tool, Tool::Hand);
}

#[test]
fn a_click_on_a_page_takes_the_keys_back_from_the_tree() {
    let mut rt = app();
    open_outline(&mut rt);
    click_entry(&mut rt, "Viewer Test Document");
    let v = rect(&rt, "viewport");
    click(&mut rt, (v[0] + v[2] / 2.0, v[1] + 40.0), 1);
    settle(&mut rt);
    let scroll = rt.state.scroll.get();
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("0"));
    assert!(rt.state.scroll.get()[1] > scroll[1], "Down scrolls the document");
    // And a click on a link, which jumps.
    click_entry(&mut rt, "Viewer Test Document");
    click_link(&mut rt, TO_PAGE_2);
    let scroll = rt.state.scroll.get();
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("0"));
    assert!(rt.state.scroll.get()[1] > scroll[1], "Down scrolls the document");
}

#[test]
fn in_the_tree_f9_alt_left_ctrl_c_and_the_mouse_buttons_still_work() {
    let mut rt = app();
    open_outline(&mut rt);
    let start = rt.state.scroll.get();
    click_entry(&mut rt, "3 Conclusions");
    let landed = rt.state.scroll.get();
    rt.key(KeyEvent { key: Key::Command('a'), mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
    assert!(copied(&mut rt).contains("Viewer Test Document"), "Ctrl+A, Ctrl+C");
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), start, "Alt+Left");
    let v = rect(&rt, "viewport");
    mouse_button(&mut rt, (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0), PointerButton::Forward);
    assert_eq!(rt.state.scroll.get(), landed, "the mouse's forward button");
    alt(&mut rt, Key::Left);
    alt(&mut rt, Key::Right);
    assert_eq!(rt.state.scroll.get(), landed, "Alt+Right");
    let row = drawn_row(&rt, "Appendix");
    mouse_button(&mut rt, (row[0] + row[2] / 2.0, row[1] + row[3] / 2.0), PointerButton::Back);
    assert_eq!(rt.state.scroll.get(), start, "the mouse's back button, over the sidebar");
    let zoom = rt.state.zoom;
    ctrl_wheel(&mut rt, v[0] + v[2] / 2.0, v[1] + v[3] / 2.0, -120.0);
    settle(&mut rt);
    assert_ne!(rt.state.zoom, zoom, "Ctrl+wheel over the page");
    press_key(&mut rt, Key::Function(9));
    assert!(!sidebar_shown(&rt), "F9");
}

#[test]
fn space_in_the_tree_is_the_trees_even_with_no_entry_chosen() {
    let mut rt = app();
    open_outline(&mut rt);
    // The triangle focuses the tree without choosing an entry (rune-kit's model passes Space on
    // then; it doesn't reach the window's keys).
    click_triangle(&mut rt, "2 Second Page");
    assert_eq!(rt.state.per_doc.outline.cursor(), None);
    type_key(&mut rt, " ", Mods::default());
    assert!(!rt.state.space_held, "Space doesn't take the Hand tool");
    assert_eq!(rt.state.current_tool(), Tool::Select);
}

#[test]
fn a_document_that_asks_for_its_outline_opens_with_the_sidebar_and_the_open_state_carries_over() {
    let mut rt = app();
    open_document(&mut rt, Path::new(OUTLINE_OPEN));
    assert!(sidebar_shown(&rt), "it asks");
    assert_eq!(tree_rows(&rt), ["Opens with its outline"]);
    press_key(&mut rt, Key::Function(9));
    open_document(&mut rt, Path::new(SAMPLE));
    assert!(!sidebar_shown(&rt), "closed stays closed");
    open_outline(&mut rt);
    let none = without_outline();
    open_document(&mut rt, &none);
    assert!(sidebar_shown(&rt), "open stays open");
    assert!(overlay(&rt, "thumbnails").is_some(), "on Pages, without an outline");
    open_document(&mut rt, Path::new(SAMPLE));
    assert!(overlay(&rt, "outline").is_some(), "the reader's Outline again");
    std::fs::remove_file(none).ok();
}

#[test]
fn another_documents_tree_starts_with_its_own_open_entries() {
    let mut rt = app();
    open_outline(&mut rt);
    click_triangle(&mut rt, "2 Second Page");
    click_entry(&mut rt, "3 Conclusions");
    open_document(&mut rt, Path::new(SAMPLE));
    assert_eq!(tree_rows(&rt), STARTING_ROWS);
    assert_eq!(rt.state.per_doc.outline.cursor(), None);
}

#[test]
fn without_a_document_there_is_no_sidebar_button() {
    let mut s = new_state(true);
    s.sidebar_open = true;
    let mut rt = Runtime::new(s, view, WINDOW, Env { system_dark: true, scale: 2.0 });
    settle(&mut rt);
    assert!(sidebar_button(&rt).is_none());
    assert!(!sidebar_shown(&rt));
}

/// (Rune reports the levels from 0.)
#[test]
fn assistive_tech_reads_the_outline_as_a_tree_with_levels_and_open_entries() {
    let mut rt = app();
    open_outline(&mut rt);
    let tree = rt.accessibility_tree();
    let (_, outline) = tree.nodes.iter().find(|(_, n)| n.author_id() == Some("outline")).expect("the tree");
    assert_eq!((outline.role(), outline.label()), (rune::accesskit::Role::Tree, Some("Outline")));
    let items: Vec<(String, usize, Option<bool>)> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == rune::accesskit::Role::TreeItem)
        .map(|(_, n)| (n.label().unwrap_or_default().to_string(), n.level().unwrap_or(0), n.is_expanded()))
        .collect();
    assert_eq!(
        items,
        [
            ("Viewer Test Document".into(), 0, Some(true)),
            ("1 Introduction".into(), 1, None),
            ("2 Second Page".into(), 0, Some(false)),
            ("Appendix".into(), 0, Some(true)),
            ("3 Conclusions".into(), 1, None),
            (WEB_ENTRY.into(), 1, None),
        ]
    );
}

// -- Sidebar width --------------------------------------------------------------------------------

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

#[test]
fn the_grip_sits_at_the_sidebars_edge_with_the_column_resize_cursor() {
    let mut rt = app();
    open_outline(&mut rt);
    let [x, _, w, _] = rt.presented("sidebar-grip").unwrap().0;
    assert!(x < 240.0 && x + w >= 240.0 - 0.5, "at the sidebar's right edge: {x} + {w}");
    let at = over_grip(&rt);
    assert_eq!(cursor_at(&mut rt, at), Cursor::ResizeColumn);
}

#[test]
fn dragging_the_grip_resizes_the_sidebar_and_fit_width_follows() {
    let mut rt = app();
    open_outline(&mut rt);
    let zoom = rt.state.zoom;
    drag_grip(&mut rt, 100.0);
    assert_eq!(sidebar_width(&rt), 340.0);
    assert!(rt.presented("viewport").unwrap().0[0] >= 340.0, "the pages to its right");
    assert!(rt.state.zoom < zoom, "the pages fit the narrower room: {} < {zoom}", rt.state.zoom);
    let page = drawn(&rt, 2);
    assert!((page[2] - (WINDOW.0 - 340.0 - 2.0 * PAD)).abs() < 1.5, "the landscape page fills the room left: {page:?}");
    drag_grip(&mut rt, -60.0);
    assert_eq!(sidebar_width(&rt), 280.0, "and narrower again");
}

#[test]
fn fit_page_follows_the_sidebars_width() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    key(&mut rt, Key::End);
    resize(&mut rt, 900.0, WINDOW.1);
    open_outline(&mut rt);
    // The landscape page in the room beside a 240-point sidebar: (900 - 240 - 2 * 20) / 792.
    assert!((rt.state.zoom - 0.783).abs() < 0.002, "{}", rt.state.zoom);
    drag_grip(&mut rt, 100.0);
    // (900 - 340 - 2 * 20) / 792.
    assert!((rt.state.zoom - 0.657).abs() < 0.002, "{}", rt.state.zoom);
    assert_centered(drawn(&rt, 2), rt.presented("viewport").unwrap().0);
}

#[test]
fn the_sidebar_is_never_narrower_than_160_or_wider_than_640_points() {
    let mut rt = app();
    resize(&mut rt, 1400.0, WINDOW.1);
    open_outline(&mut rt);
    drag_grip(&mut rt, -200.0);
    assert_eq!(sidebar_width(&rt), 160.0);
    drag_grip(&mut rt, 600.0);
    assert_eq!(sidebar_width(&rt), 640.0);
    resize(&mut rt, 1800.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 640.0, "not wider in a wider window: the drag went no further");
    resize(&mut rt, 1400.0, WINDOW.1);
    drag_grip(&mut rt, -10.0);
    assert_eq!(sidebar_width(&rt), 630.0, "a drag back narrows it at once");
}

#[test]
fn in_a_narrow_window_the_sidebar_takes_at_most_half_and_widens_again_with_the_window() {
    let mut rt = app();
    open_outline(&mut rt);
    drag_grip(&mut rt, 160.0);
    assert_eq!(sidebar_width(&rt), 400.0);
    resize(&mut rt, 600.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 300.0, "half the window");
    assert!(rt.presented("viewport").unwrap().0[0] >= 300.0);
    resize(&mut rt, WINDOW.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 400.0, "its own width back");
    resize(&mut rt, 300.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 150.0, "half the window wins over 160 points");
}

#[test]
fn a_drag_in_a_narrow_window_starts_from_the_width_that_shows() {
    let mut rt = app();
    open_outline(&mut rt);
    drag_grip(&mut rt, 160.0);
    resize(&mut rt, 600.0, WINDOW.1);
    drag_grip(&mut rt, -20.0);
    assert_eq!(sidebar_width(&rt), 280.0, "the grip follows the pointer");
    resize(&mut rt, WINDOW.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 280.0, "the width the reader chose");
}

#[test]
fn a_drag_past_half_the_window_keeps_a_width_the_reader_saw() {
    let mut rt = app();
    open_outline(&mut rt);
    drag_grip(&mut rt, 160.0);
    resize(&mut rt, 600.0, WINDOW.1);
    drag_grip(&mut rt, 50.0);
    assert_eq!(sidebar_width(&rt), 300.0, "no wider than half the window");
    resize(&mut rt, WINDOW.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 400.0, "the width from before the drag");

    drag_grip(&mut rt, -160.0);
    resize(&mut rt, 800.0, WINDOW.1);
    drag_grip(&mut rt, 200.0);
    assert_eq!(sidebar_width(&rt), 400.0, "stopped at half the window");
    resize(&mut rt, 1400.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 400.0, "where it stopped, not where the pointer went");
}

#[test]
fn the_sidebars_width_carries_over_to_the_next_document() {
    let mut rt = app();
    open_outline(&mut rt);
    drag_grip(&mut rt, 60.0);
    open_document(&mut rt, Path::new(OUTLINE_OPEN));
    assert_eq!(sidebar_width(&rt), 300.0);
    press_key(&mut rt, Key::Function(9));
    press_key(&mut rt, Key::Function(9));
    assert_eq!(sidebar_width(&rt), 300.0, "and when it shows again");
}

#[test]
fn escape_during_a_drag_puts_the_width_back() {
    let mut rt = app();
    open_outline(&mut rt);
    let (x, y) = over_grip(&rt);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x + 80.0, y);
    rt.frame(1.0 / 60.0);
    settle(&mut rt);
    assert_eq!(sidebar_width(&rt), 320.0);
    key(&mut rt, Key::Escape);
    rt.pointer_up(x + 80.0, y);
    settle(&mut rt);
    assert_eq!(sidebar_width(&rt), 240.0);
}

#[test]
fn assistive_tech_reads_the_grip_as_a_separator_with_the_width_and_steps_it() {
    let mut rt = app();
    open_outline(&mut rt);
    let grip = |rt: &Runtime<State>| {
        let tree = rt.accessibility_tree();
        let (_, n) =
            tree.nodes.iter().find(|(_, n)| n.author_id() == Some("sidebar-grip")).expect("the grip in the tree");
        (n.role(), n.label().map(str::to_string), n.numeric_value(), n.min_numeric_value(), n.max_numeric_value())
    };
    assert_eq!(
        grip(&rt),
        (rune::accesskit::Role::Splitter, Some("Resize sidebar".into()), Some(240.0), Some(160.0), Some(500.0)),
        "at most half the window"
    );
    assert!(rt.accessibility_action("sidebar-grip", rune::accesskit::Action::Increment, None));
    settle(&mut rt);
    assert_eq!(sidebar_width(&rt), 248.0);
    assert_eq!(grip(&rt).2, Some(248.0));
    resize(&mut rt, 500.0, WINDOW.1);
    assert_eq!(grip(&rt).4, Some(250.0), "at most half the window");
    assert!(rt.accessibility_action("sidebar-grip", rune::accesskit::Action::Increment, None));
    settle(&mut rt);
    resize(&mut rt, WINDOW.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 250.0, "a step stops at half the window too");
}

// -- Outline entries with web addresses -----------------------------------------------------------

/// The fixture's outline entry that leads to a web address, and the address.
const WEB_ENTRY: &str = "The project on the web";
const WEB_ENTRY_ADDRESS: &str = "https://example.com/pagurus-pdf";

/// The viewer recording what it's asked to open, with the sidebar shown.
fn tree_recording() -> (Runtime<State>, Rc<RefCell<Vec<String>>>) {
    let (mut rt, opened) = app_recording();
    open_outline(&mut rt);
    (rt, opened)
}

#[test]
fn a_click_on_a_web_address_entry_asks_before_opening_it() {
    let (mut rt, opened) = tree_recording();
    let scroll = rt.state.scroll.get();
    click_entry(&mut rt, WEB_ENTRY);
    assert!(dialog_open(&rt), "the dialog asks");
    assert_eq!(dialog_texts(&rt)[1], WEB_ENTRY_ADDRESS);
    assert!(opened.borrow().is_empty());
    assert_eq!(rt.state.scroll.get(), scroll, "the view stays");
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("2.1"), "the entry is selected");
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert_eq!(*opened.borrow(), [WEB_ENTRY_ADDRESS], "Open opens it");
}

#[test]
fn a_ctrl_click_on_a_web_address_entry_opens_it_without_asking() {
    let (mut rt, opened) = tree_recording();
    let at = over_title(&rt, WEB_ENTRY);
    with_ctrl(&mut rt, |rt| click(rt, at, 1));
    settle(&mut rt);
    assert!(!dialog_open(&rt));
    assert_eq!(*opened.borrow(), [WEB_ENTRY_ADDRESS]);
}

#[test]
fn enter_or_space_on_a_web_address_entry_asks() {
    for k in [Key::Enter, Key::Text(" ".into())] {
        let (mut rt, opened) = tree_recording();
        click_entry(&mut rt, "3 Conclusions");
        press_key(&mut rt, Key::Down);
        assert!(!dialog_open(&rt), "moving onto it doesn't ask");
        press_key(&mut rt, k.clone());
        assert!(dialog_open(&rt), "{k:?} asks");
        assert!(opened.borrow().is_empty());
        press_key(&mut rt, Key::Escape);
        assert!(!dialog_open(&rt));
        assert!(opened.borrow().is_empty(), "Esc opened nothing");
    }
}

#[test]
fn moving_onto_a_web_address_entry_with_the_keys_opens_nothing_and_doesnt_jump() {
    let (mut rt, opened) = tree_recording();
    click_entry(&mut rt, "3 Conclusions");
    let scroll = rt.state.scroll.get();
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("2.1"));
    press_key(&mut rt, Key::Up);
    press_key(&mut rt, Key::End);
    press_key(&mut rt, Key::Home);
    press_key(&mut rt, Key::End);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("2.1"));
    assert!(!dialog_open(&rt));
    assert!(opened.borrow().is_empty());
    assert_ne!(rt.state.scroll.get(), scroll, "Home jumped");
    assert_eq!(shown_text(&rt, "pageno"), "1 / 3", "and End didn't jump from there");
}

#[test]
fn resting_on_a_web_address_entry_shows_its_address_and_how_to_open_it_at_once() {
    let mut rt = app();
    open_outline(&mut rt);
    let at = over_title(&rt, WEB_ENTRY);
    let tooltip = Some(format!("{WEB_ENTRY}\n{WEB_ENTRY_ADDRESS}\nCtrl+click to open"));
    assert_eq!(tooltip_at(&mut rt, at), tooltip, "the title, then the address");
    let at = over_title(&rt, "3 Conclusions");
    assert_eq!(tooltip_at(&mut rt, at), None, "an entry that fits and leads to a place has none");
    // Cut off in a narrow sidebar, the title is still there in full.
    drag_grip(&mut rt, -80.0);
    let [x, y, w, h] = drawn_row(&rt, WEB_ENTRY);
    for f in [0.3, 0.6, 0.95] {
        assert_eq!(tooltip_at(&mut rt, (x + w * f, y + h / 2.0)), tooltip, "at {f} of the row");
    }
}

#[test]
fn assistive_tech_activating_a_web_address_entry_asks_even_with_ctrl_held() {
    let (mut rt, opened) = tree_recording();
    let id = tree_row(&rt, WEB_ENTRY).key.expect("the row's key");
    // Ctrl stays held while the frame runs the action.
    with_ctrl(&mut rt, |rt| {
        assert!(rt.accessibility_action(&id, rune::accesskit::Action::Click, None));
        settle(rt);
    });
    assert!(dialog_open(&rt), "it asks");
    assert!(opened.borrow().is_empty());
}

#[test]
fn enter_or_space_on_a_web_address_entry_with_entries_under_it_asks_too() {
    for k in [Key::Enter, Key::Text(" ".into())] {
        let (mut rt, opened) = tree_recording();
        let site = pdfcore::Action::Open(WebAddress::new(WEB_ENTRY_ADDRESS).unwrap());
        let child = pdfcore::OutlineEntry { title: "Under it".into(), open: false, action: None, children: Vec::new() };
        let entry =
            pdfcore::OutlineEntry { title: "A site".into(), open: true, action: Some(site), children: vec![child] };
        rt.update(|s, _| s.per_doc.outline = crate::outline::tree(vec![entry]));
        settle(&mut rt);
        click_entry(&mut rt, "Under it");
        press_key(&mut rt, Key::Up);
        assert!(!dialog_open(&rt), "moving onto it doesn't ask");
        press_key(&mut rt, k.clone());
        assert!(dialog_open(&rt), "{k:?} asks");
        assert_eq!(tree_rows(&rt), ["A site", "Under it"], "{k:?} doesn't close it");
        assert!(opened.borrow().is_empty());
    }
}

/// The app id the window reports (Wayland `app_id`, X11 `WM_CLASS`) is the one the desktop entry,
/// icons and metainfo are named after, and a valid D-Bus-style id as the desktop entry spec asks:
/// two or more dot-separated elements of `[A-Za-z0-9_-]`, none empty or starting with a digit.
/// Rune decodes the window icon's bytes when it's set, so a broken or missing render fails here
/// rather than leaving the window without an icon.
#[test]
fn app_icon_is_an_image_rune_reads() {
    rune::set_app_icon(APP_ICON).unwrap();
}

#[test]
fn app_id_is_the_desktop_entry_id() {
    assert_eq!(APP_ID, "io.github.jstucke.PagurusPDF");
    let elements: Vec<&str> = APP_ID.split('.').collect();
    assert!(elements.len() >= 2 && APP_ID.len() <= 255);
    for e in elements {
        assert!(!e.is_empty() && !e.starts_with(|c: char| c.is_ascii_digit()), "{e:?}");
        assert!(e.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'), "{e:?}");
    }
}
