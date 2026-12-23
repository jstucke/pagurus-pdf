//! The toolbar: the sidebar, open, save and save as, print, sign, undo and redo, copy and mark
//! progress, tools, the Mark controls (see `marks`), view modes, Back and Forward, page
//! navigation, zoom, the fits and the settings. Buttons show icons, their names in tooltips; the file's name
//! is in the window's title (see `edit`), not here. In a window too narrow for them all, groups
//! of buttons move into the More menu at the toolbar's end, the least needed first; the
//! Sidebar, Open, Save and Mark buttons stay.

use rune::tok::{self, radius, space, type_};
use rune::{El, Icon, Tx, el, icon, row, text};
use rune_kit::{Kit, Menu, MenuItem, Placement};

use super::icons::{
    ARROW_LEFT, ARROW_RIGHT, CURSOR_TEXT, DOTS_THREE, FILE, FILE_ARROW_DOWN, FIT_HEIGHT, FIT_WIDTH, FLOPPY_DISK,
    FOLDER_OPEN, GEAR, HAND, PRINTER, REDO, ROWS, SIDEBAR, SIGNATURE, UNDO,
};
use super::marks::mark_buttons;
use crate::TOOLBAR_H;
use crate::navigation::Fit;
use crate::state::State;
use crate::tool::Tool;
use crate::view_mode::ViewMode;

/// How opaque a disabled button is drawn, as rune-kit draws its disabled controls.
pub(super) const DISABLED_OPACITY: f32 = 0.5;

/// What every toolbar button shares: a rounded box 28 points high.
pub(super) fn button_shape(key: &str) -> El {
    el().key(key.to_string()).h(28.0).min_w(28.0).radius(radius::SM).center()
}

/// A toolbar button that can be used: lit on hover and press.
pub(super) fn button_base(key: &str, t: &tok::Theme) -> El {
    button_shape(key).hover(t.hover).press(t.press)
}

/// A button that draws `glyph`. `name` is its tooltip and accessible name, so a screen reader
/// says "Next page" where the button shows "›".
fn glyph_button(glyph: &str, name: &'static str, key: &str, t: &tok::Theme) -> El {
    button_base(key, t)
        .px(space::S2)
        .label_static(name)
        .help(name)
        .child(text(glyph).font(type_::LABEL).color(t.text).a11y_hidden())
}

/// Button `b` that toggles: drawn pressed, and checked for assistive tech, while `on`.
fn toggle(b: El, on: bool, t: &tok::Theme) -> El {
    let b = b.role("button").checked(on);
    if on { b.fill(t.control_off) } else { b }
}

/// Button `b` showing `icon_`, with `name` as its tooltip and accessible name.
fn with_icon(b: El, icon_: &'static Icon, name: &'static str, t: &tok::Theme) -> El {
    b.w(28.0).label_static(name).help(name).child(icon(icon_, 18.0).color(t.text))
}

/// An icon button, drawn pressed while `on`. `name` is its tooltip and accessible name.
fn icon_button(icon_: &'static Icon, name: &'static str, key: &str, on: bool, t: &tok::Theme) -> El {
    toggle(with_icon(button_base(key, t), icon_, name, t), on, t)
}

/// An icon button that runs `press`. While `enabled` is false it's dimmed, doesn't light up on
/// hover or press, ignores presses, and assistive technology reads it as disabled. `name` is its
/// tooltip and accessible name.
pub(super) fn action_icon_button(
    icon_: &'static Icon,
    name: &'static str,
    key: &str,
    enabled: bool,
    t: &tok::Theme,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    if enabled {
        with_icon(button_base(key, t), icon_, name, t).on_press_tx(press)
    } else {
        with_icon(button_shape(key), icon_, name, t).role("button").disabled(true).layer_opacity(DISABLED_OPACITY)
    }
}

/// `button` with `why` as its tooltip (and what assistive technology reads), if it's disabled
/// for a reason.
pub(super) fn with_reason(button: El, why: Option<&'static str>) -> El {
    match why {
        Some(why) => button.help(why),
        None => button,
    }
}

/// Print…: disabled with no document, and saying why where printing isn't available.
fn print_button(s: &State, t: &tok::Theme) -> El {
    let blocked = s.print_blocked();
    let enabled = s.doc.is_some() && blocked.is_none();
    with_reason(
        action_icon_button(&PRINTER, "Print… (Ctrl+P)", "print", enabled, t, |s, tx| s.request_print(tx)),
        blocked,
    )
}

/// Sign…: drawn pressed in placing mode (see `placing`); disabled, saying why, where the document
/// can't be signed.
fn sign_button(s: &State, t: &tok::Theme) -> El {
    match s.sign_blocked() {
        Some(why) => with_reason(action_icon_button(&SIGNATURE, "Sign…", "sign", false, t, |_, _| {}), Some(why)),
        None => icon_button(&SIGNATURE, "Sign…", "sign", s.is_placing(), t).on_press_tx(State::press_sign),
    }
}

/// Settings: there with or without a document.
fn settings_button(t: &tok::Theme) -> El {
    with_icon(button_base("settings", t), &GEAR, "Settings (Ctrl+,)", t).on_press(State::show_settings)
}

/// An icon button that chooses `tool`, drawn pressed while it's the current tool; disabled
/// without pages (`State::no_pages`).
fn tool_button(s: &State, tool: Tool, icon_: &'static Icon, name: &'static str, key: &str, t: &tok::Theme) -> El {
    if s.no_pages() {
        return no_pages(icon_, name, key, t);
    }
    icon_button(icon_, name, key, s.current_tool() == tool, t).on_press(move |s: &mut State| s.tool = tool)
}

/// A disabled icon button, saying no pages show.
fn no_pages(icon_: &'static Icon, name: &'static str, key: &str, t: &tok::Theme) -> El {
    with_reason(action_icon_button(icon_, name, key, false, t, |_, _| {}), Some(crate::form::NO_PAGES))
}

/// A disabled glyph button, saying no pages show.
fn no_pages_glyph(glyph: &str, name: &'static str, key: &str, t: &tok::Theme) -> El {
    button_shape(key)
        .px(space::S2)
        .label_static(name)
        .role("button")
        .disabled(true)
        .layer_opacity(DISABLED_OPACITY)
        .help(crate::form::NO_PAGES)
        .child(text(glyph).font(type_::LABEL).color(t.text).a11y_hidden())
}

/// An icon button that chooses view mode `view_mode`, drawn pressed while it's the view mode.
fn view_mode_button(
    s: &State,
    view_mode: ViewMode,
    icon_: &'static Icon,
    name: &'static str,
    key: &str,
    t: &tok::Theme,
) -> El {
    if s.no_pages() {
        return no_pages(icon_, name, key, t);
    }
    icon_button(icon_, name, key, s.view_mode == view_mode, t)
        .on_press_tx(move |s: &mut State, tx| s.set_view_mode(view_mode, tx))
}

/// An icon button that turns on the automatic zoom `fit`, drawn pressed while it's on.
fn fit_button(s: &State, fit: Fit, icon_: &'static Icon, name: &'static str, key: &str, t: &tok::Theme) -> El {
    // Without pages, there is no page height to fit.
    if s.no_pages() && fit == Fit::Height {
        return no_pages(icon_, name, key, t);
    }
    icon_button(icon_, name, key, s.fit == Some(fit), t).on_press(move |s: &mut State| s.set_fit(fit))
}

/// A group of toolbar buttons that moves into the More menu, whole, when the window is too narrow
/// for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    /// Save As…, Print… and Sign….
    SaveAsPrint,
    /// Undo and Redo.
    UndoRedo,
    /// The Hand and Select tools.
    Tools,
    /// Continuous and Single page.
    ViewModes,
    /// Back and Forward.
    History,
    /// Previous page, the page number and Next page.
    Pages,
    /// Zoom out, the zoom and Zoom in.
    Zoom,
    /// Fit width and Fit height.
    Fits,
    /// Settings.
    Settings,
}

impl Group {
    /// The groups in the order they move into the More menu, the least needed first: each has a
    /// key or the window's edge for what it does.
    const MOVE_ORDER: [Group; 9] = [
        Group::Settings,
        Group::ViewModes,
        Group::Fits,
        Group::History,
        Group::Tools,
        Group::SaveAsPrint,
        Group::UndoRedo,
        Group::Pages,
        Group::Zoom,
    ];

    /// The groups at the toolbar's right, in its order; a gap goes between two that show (Fits
    /// sits by Zoom, without one).
    const RIGHT: [Group; 7] =
        [Group::Tools, Group::ViewModes, Group::History, Group::Pages, Group::Zoom, Group::Fits, Group::Settings];

    /// How wide it is in the toolbar, the gaps after its parts included.
    fn width(self, s: &State, pages: usize) -> f32 {
        let two = 2.0 * SLOT;
        match self {
            Group::SaveAsPrint => 3.0 * SLOT,
            Group::Tools | Group::ViewModes | Group::History | Group::Fits => two,
            Group::Settings => SLOT,
            // The gap before it.
            Group::UndoRedo => SEPARATOR + two,
            Group::Pages => two + text_width(&page_number(s, pages)) + space::S1,
            Group::Zoom => two + ZOOM_W + space::S1,
        }
    }
}

/// How wide a button is in the toolbar, with the gap after it.
const SLOT: f32 = 28.0 + space::S1;
/// How wide a gap between two groups is, with the gap after it.
const SEPARATOR: f32 = 2.0 * space::S1;
/// How wide the zoom's text is at least.
const ZOOM_W: f32 = 44.0;
/// How wide the Mark controls are (Mark and Mark options).
const MARK_W: f32 = 44.0;

/// About how wide `text` is in the toolbar's font, erring wide (its glyphs average less).
fn text_width(text: &str) -> f32 {
    7.0 * text.chars().count() as f32
}

/// The page number, as the toolbar shows it ("3 / 12").
fn page_number(s: &State, pages: usize) -> String {
    format!("{} / {}", s.page + 1, pages)
}

/// What the toolbar says while a copy or a mark waits for text ("Copying… 12 pages to go").
fn waiting(s: &State) -> Option<String> {
    (s.copy_pending || s.mark_pending.is_some()).then(|| {
        let doing = if s.copy_pending { "Copying" } else { "Marking" };
        format!("{doing}… {} pages to go", s.missing_text().len())
    })
}

/// The groups that move into the More menu for the toolbar to fit `width` points.
fn moved(s: &State, pages: usize, width: f32) -> Vec<Group> {
    let kept =
        |moved: &[Group]| Group::RIGHT.iter().filter(|g| **g != Group::Fits && !moved.contains(g)).count() as f32;
    let need = |moved: &[Group]| {
        // Padding; the sidebar and the gap after it; Open; Save; the spacer; the Mark controls.
        let mut w = 2.0 * space::S2 + SLOT + SEPARATOR + 2.0 * SLOT + space::S1 + MARK_W + space::S1;
        w += waiting(s).map_or(0.0, |t| text_width(&t) + space::S2 + space::S1);
        w += Group::MOVE_ORDER.iter().filter(|g| !moved.contains(g)).map(|g| g.width(s, pages)).sum::<f32>();
        // A gap between each two groups at the right, the Mark controls among them.
        w += kept(moved) * SEPARATOR;
        if !moved.is_empty() {
            w += SEPARATOR + SLOT;
        }
        w
    };
    let mut moved = Vec::new();
    for g in Group::MOVE_ORDER {
        if need(&moved) <= width {
            break;
        }
        moved.push(g);
    }
    moved
}

/// The toolbar, `width` points wide: groups of buttons that don't fit move into the More menu at
/// its end (see `Group`). The Mark menu and the More menu, while open, go into `layer`.
pub(super) fn toolbar(s: &State, width: f32, t: &tok::Theme, k: &Kit, layer: &mut Vec<El>) -> El {
    let mut bar = row()
        .key("toolbar")
        .w_full()
        .h(TOOLBAR_H)
        .px(space::S2)
        .gap(space::S1)
        .center_y()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.separator);
    if s.doc.is_some() {
        // Pressed while the sidebar shows.
        let sidebar = icon_button(&SIDEBAR, "Sidebar (F9)", "sidebar", s.sidebar_shown(), t)
            .on_press_tx(|s: &mut State, tx| s.toggle_sidebar(tx));
        bar = bar.child(sidebar).child(el().w(space::S1));
    }
    bar = bar.child(
        with_icon(button_base("open", t), &FOLDER_OPEN, "Open… (Ctrl+O)", t)
            .on_press_tx(|s: &mut State, tx| s.request_open_dialog(tx)),
    );
    let Some(doc) = &s.doc else {
        s.more_shown.set(false);
        let spacer = el().key("spacer").grow(1.0).min_w(0.0);
        return bar.child(print_button(s, t)).child(spacer).child(settings_button(t));
    };
    let pages = doc.pages.len();
    let moved = moved(s, pages, width);
    s.more_shown.set(!moved.is_empty());
    let shows = |g: Group| !moved.contains(&g);
    bar =
        bar.child(action_icon_button(&FLOPPY_DISK, "Save (Ctrl+S)", "save", s.dirty(), t, |s, tx| s.request_save(tx)));
    if shows(Group::SaveAsPrint) {
        bar = bar
            .child(action_icon_button(&FILE_ARROW_DOWN, "Save As… (Ctrl+Shift+S)", "save-as", true, t, |s, tx| {
                s.ask_save_as(tx)
            }))
            .child(print_button(s, t))
            .child(sign_button(s, t));
    }
    if shows(Group::UndoRedo) {
        bar = bar
            .child(el().w(space::S1))
            .child(action_icon_button(&UNDO, "Undo (Ctrl+Z)", "undo", s.can_undo(), t, |s, tx| s.undo(tx)))
            .child(action_icon_button(&REDO, "Redo (Ctrl+Shift+Z)", "redo", s.can_redo(), t, |s, tx| s.redo(tx)));
    }
    // What follows sits at the right.
    bar = bar.child(el().key("spacer").grow(1.0).min_w(0.0));
    if let Some(waiting) = waiting(s) {
        bar = bar.child(text(waiting).key("copying").font(type_::BODY).color(t.text_secondary).mr(space::S2));
    }
    // The groups at the right, the Mark controls after the tools, a gap between each two.
    let mut parts: Vec<Vec<El>> = Vec::new();
    for g in Group::RIGHT.into_iter().filter(|g| shows(*g)) {
        let els = group_buttons(s, g, pages, t);
        match parts.last_mut() {
            Some(last) if g == Group::Fits && shows(Group::Zoom) => last.extend(els),
            _ => parts.push(els),
        }
        if g == Group::Tools {
            parts.push(vec![mark_buttons(s, t, k, layer)]);
        }
    }
    if !shows(Group::Tools) {
        parts.insert(0, vec![mark_buttons(s, t, k, layer)]);
    }
    if !moved.is_empty() {
        parts.push(vec![more_menu(s, &moved, pages, t, k, layer)]);
    }
    for (i, part) in parts.into_iter().enumerate() {
        if i > 0 {
            bar = bar.child(el().w(space::S1));
        }
        for e in part {
            bar = bar.child(e);
        }
    }
    bar
}

/// The buttons of right-hand group `g`.
fn group_buttons(s: &State, g: Group, pages: usize, t: &tok::Theme) -> Vec<El> {
    match g {
        Group::Tools => vec![
            tool_button(s, Tool::Hand, &HAND, "Hand tool (H)", "hand", t),
            tool_button(s, Tool::Select, &CURSOR_TEXT, "Select tool (V)", "select", t),
        ],
        Group::ViewModes => vec![
            view_mode_button(s, ViewMode::Continuous, &ROWS, "Continuous", "continuous", t),
            view_mode_button(s, ViewMode::SinglePage, &FILE, "Single page", "singlepage", t),
        ],
        Group::History => vec![
            action_icon_button(&ARROW_LEFT, "Back (Alt+Left)", "back", s.history.can_go_back(), t, |s, tx| {
                s.go_back(tx)
            }),
            action_icon_button(
                &ARROW_RIGHT,
                "Forward (Alt+Right)",
                "forward",
                s.history.can_go_forward(),
                t,
                |s, tx| s.go_forward(tx),
            ),
        ],
        Group::Pages if s.no_pages() => vec![
            no_pages_glyph("‹", "Previous page", "prev", t),
            text(page_number(s, pages))
                .key("pageno")
                .font(type_::BODY)
                .color(t.text_secondary)
                .opacity(DISABLED_OPACITY),
            no_pages_glyph("›", "Next page", "next", t),
        ],
        Group::Pages => vec![
            glyph_button("‹", "Previous page", "prev", t)
                .on_press_tx(|s: &mut State, tx| s.go_to_page(s.page.saturating_sub(1), tx)),
            text(page_number(s, pages)).key("pageno").font(type_::BODY).color(t.text_secondary),
            glyph_button("›", "Next page", "next", t).on_press_tx(|s: &mut State, tx| s.go_to_page(s.page + 1, tx)),
        ],
        Group::Zoom => vec![
            glyph_button("−", "Zoom out", "zoomout", t).on_press_tx(|s: &mut State, tx| s.zoom_step(false, tx)),
            text(format!("{:.0} %", s.zoom * 100.0))
                .key("zoom")
                .font(type_::BODY)
                .color(t.text_secondary)
                .min_w(ZOOM_W)
                .align(rune::Align::Center),
            glyph_button("+", "Zoom in", "zoomin", t).on_press_tx(|s: &mut State, tx| s.zoom_step(true, tx)),
        ],
        Group::Fits => vec![
            fit_button(s, Fit::Width, &FIT_WIDTH, "Fit width", "fitwidth", t),
            fit_button(s, Fit::Height, &FIT_HEIGHT, "Fit height", "fitheight", t),
        ],
        Group::Settings => vec![settings_button(t)],
        Group::SaveAsPrint | Group::UndoRedo => Vec::new(),
    }
}

/// Menu item `label`, keyed `more-<key>`, that closes the More menu and does `f`.
fn more_item(label: &str, key: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> MenuItem {
    MenuItem::new(label).key(format!("more-{key}")).on_select_tx(move |s: &mut State, tx| {
        s.overlays.more_menu = false;
        f(s, tx);
    })
}

/// `item`, disabled and saying `why` if it's blocked for a reason.
fn blocked_item(item: MenuItem, why: Option<&'static str>) -> MenuItem {
    match why {
        Some(why) => item.disabled(true).description(why),
        None => item,
    }
}

/// The More button and its menu, which offers what the buttons of the `moved` groups do, in
/// the toolbar's order, a separator between groups.
fn more_menu(s: &State, moved: &[Group], pages: usize, t: &tok::Theme, k: &Kit, layer: &mut Vec<El>) -> El {
    let trigger =
        with_icon(button_base("more", t), &DOTS_THREE, "More", t).on_press(|s: &mut State| s.overlays.more_menu = true);
    let mut menu = Menu::new("moremenu")
        .label("More")
        .trigger(trigger)
        .open(s.overlays.more_menu)
        .placement(Placement::BottomEnd)
        .on_close(|s: &mut State| s.overlays.more_menu = false);
    let order = [
        Group::SaveAsPrint,
        Group::UndoRedo,
        Group::Tools,
        Group::ViewModes,
        Group::History,
        Group::Pages,
        Group::Zoom,
        Group::Fits,
        Group::Settings,
    ];
    for (i, g) in order.into_iter().filter(|g| moved.contains(g)).enumerate() {
        if i > 0 {
            menu = menu.separator();
        }
        menu = match g {
            Group::SaveAsPrint => {
                let print = more_item("Print…", "print", |s, tx| s.request_print(tx)).shortcut("Ctrl+P");
                let sign = more_item("Sign…", "sign", State::press_sign);
                // Checked in placing mode, and else a plain entry.
                let sign = if s.is_placing() { sign.checked(true) } else { sign };
                menu.item(more_item("Save As…", "save-as", |s, tx| s.ask_save_as(tx)).shortcut("Ctrl+Shift+S"))
                    .item(blocked_item(print, s.print_blocked()))
                    .item(blocked_item(sign, s.sign_blocked()))
            }
            Group::UndoRedo => menu
                .item(more_item("Undo", "undo", |s, tx| s.undo(tx)).shortcut("Ctrl+Z").disabled(!s.can_undo()))
                .item(more_item("Redo", "redo", |s, tx| s.redo(tx)).shortcut("Ctrl+Shift+Z").disabled(!s.can_redo())),
            Group::Tools => {
                let tool = |tool: Tool, label: &str, key: &str, shortcut: &str| {
                    more_item(label, key, move |s, _| s.tool = tool)
                        .shortcut(shortcut)
                        .checked(s.current_tool() == tool)
                        .disabled(s.no_pages())
                };
                menu.item(tool(Tool::Hand, "Hand tool", "hand", "H")).item(tool(
                    Tool::Select,
                    "Select tool",
                    "select",
                    "V",
                ))
            }
            Group::ViewModes => {
                let mode = |m: ViewMode, label: &str, key: &str| {
                    more_item(label, key, move |s, tx| s.set_view_mode(m, tx))
                        .checked(s.view_mode == m)
                        .disabled(s.no_pages())
                };
                menu.item(mode(ViewMode::Continuous, "Continuous", "continuous")).item(mode(
                    ViewMode::SinglePage,
                    "Single page",
                    "singlepage",
                ))
            }
            Group::History => menu
                .item(
                    more_item("Back", "back", |s, tx| s.go_back(tx))
                        .shortcut("Alt+Left")
                        .disabled(!s.history.can_go_back()),
                )
                .item(
                    more_item("Forward", "forward", |s, tx| s.go_forward(tx))
                        .shortcut("Alt+Right")
                        .disabled(!s.history.can_go_forward()),
                ),
            Group::Pages => menu
                .group_label(format!("Page {} of {pages}", s.page + 1))
                .item(
                    more_item("Previous page", "prev", |s, tx| s.go_to_page(s.page.saturating_sub(1), tx))
                        .disabled(s.no_pages()),
                )
                .item(more_item("Next page", "next", |s, tx| s.go_to_page(s.page + 1, tx)).disabled(s.no_pages())),
            Group::Zoom => menu
                .group_label(format!("Zoom {:.0} %", s.zoom * 100.0))
                .item(more_item("Zoom out", "zoomout", |s, tx| s.zoom_step(false, tx)).shortcut("Ctrl+−"))
                .item(more_item("Zoom in", "zoomin", |s, tx| s.zoom_step(true, tx)).shortcut("Ctrl++")),
            Group::Fits => {
                let fit = |f: Fit, label: &str, key: &str| {
                    more_item(label, key, move |s, _| s.set_fit(f))
                        .checked(s.fit == Some(f))
                        .disabled(s.no_pages() && f == Fit::Height)
                };
                menu.item(fit(Fit::Width, "Fit width", "fitwidth")).item(fit(Fit::Height, "Fit height", "fitheight"))
            }
            Group::Settings => {
                menu.item(more_item("Settings", "settings", |s, _| s.show_settings()).shortcut("Ctrl+,"))
            }
        };
    }
    menu.build(k, layer)
}

#[cfg(test)]
mod tests {
    use rune::accesskit::Node;
    use rune::{Cx, Env, Runtime};

    use super::*;
    use crate::state::new_state;

    /// Two action icon buttons: "on" (enabled) chooses the Hand tool, "off" (disabled) would
    /// choose it too.
    fn buttons(_: &State, cx: &mut Cx<State>) -> El {
        let t = tok::theme(cx.system_dark());
        let hand = |s: &mut State, _: &mut rune::Tx| s.tool = Tool::Hand;
        row()
            .child(action_icon_button(&HAND, "Enabled", "on", true, &t, hand))
            .child(action_icon_button(&HAND, "Disabled", "off", false, &t, hand))
    }

    fn rt() -> Runtime<State> {
        let mut rt = Runtime::new(new_state(true), buttons, (200.0, 100.0), Env { system_dark: true, scale: 2.0 });
        rt.frame(1.0 / 60.0);
        rt
    }

    fn middle(rt: &Runtime<State>, key: &str) -> (f32, f32) {
        let [x, y, w, h] = rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
        (x + w / 2.0, y + h / 2.0)
    }

    fn press(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = middle(rt, key);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    fn node(rt: &Runtime<State>, key: &str) -> Node {
        let tree = rt.accessibility_tree();
        tree.nodes
            .into_iter()
            .find(|(_, n)| n.author_id() == Some(key))
            .unwrap_or_else(|| panic!("{key} in the tree"))
            .1
    }

    fn hover(rt: &mut Runtime<State>, key: &str) -> f32 {
        let (x, y) = middle(rt, key);
        rt.pointer_move(x, y);
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).expect("element").hover
    }

    #[test]
    fn a_disabled_icon_button_ignores_a_press_and_says_it_is_disabled() {
        let mut rt = rt();
        press(&mut rt, "off");
        assert_eq!(rt.state.tool, Tool::Select, "the disabled button did nothing");
        assert!(node(&rt, "off").is_disabled());
        assert_eq!(node(&rt, "off").label(), Some("Disabled"));
        press(&mut rt, "on");
        assert_eq!(rt.state.tool, Tool::Hand, "the enabled one works");
        assert!(!node(&rt, "on").is_disabled());
    }

    #[test]
    fn a_disabled_icon_button_doesnt_light_up_under_the_pointer() {
        let mut rt = rt();
        assert!(hover(&mut rt, "on") > 0.0, "an enabled button lights up");
        assert_eq!(hover(&mut rt, "off"), 0.0);
    }
}
