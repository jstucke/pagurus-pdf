//! The toolbar: the sidebar, open, save and save as, print, undo and redo, file name, copy and
//! mark progress, tools, the Mark controls (see `marks`), view modes, Back and Forward, page navigation, zoom.

use rune::tok::{self, radius, space, type_};
use rune::{El, Icon, Tx, el, icon, row, text};
use rune_kit::Kit;

use super::icons::{
    ARROW_LEFT, ARROW_RIGHT, CURSOR_TEXT, FILE, FILE_ARROW_DOWN, FLOPPY_DISK, HAND, PRINTER, REDO, ROWS, SIDEBAR, UNDO,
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

fn button(label: &str, key: &str, t: &tok::Theme) -> El {
    button_base(key, t).px(space::S2).child(text(label).font(type_::LABEL).color(t.text))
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

/// Print…: disabled with no document, and saying why when the document can't be printed.
fn print_button(s: &State, t: &tok::Theme) -> El {
    let blocked = s.print_blocked();
    let enabled = s.doc.is_some() && blocked.is_none();
    with_reason(
        action_icon_button(&PRINTER, "Print… (Ctrl+P)", "print", enabled, t, |s, tx| s.request_print(tx)),
        blocked,
    )
}

/// An icon button that chooses `tool`, drawn pressed while it's the current tool.
fn tool_button(s: &State, tool: Tool, icon_: &'static Icon, name: &'static str, key: &str, t: &tok::Theme) -> El {
    icon_button(icon_, name, key, s.current_tool() == tool, t).on_press(move |s: &mut State| s.tool = tool)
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
    icon_button(icon_, name, key, s.view_mode == view_mode, t)
        .on_press_tx(move |s: &mut State, tx| s.set_view_mode(view_mode, tx))
}

/// A text button that turns on the automatic zoom `fit`, drawn pressed while it's on.
fn fit_button(s: &State, fit: Fit, label: &'static str, key: &str, t: &tok::Theme) -> El {
    toggle(button(label, key, t).label_static(label), s.fit == Some(fit), t)
        .on_press(move |s: &mut State| s.set_fit(fit))
}

/// The toolbar; the Mark menu, while open under its button, goes into `layer`.
pub(super) fn toolbar(s: &State, t: &tok::Theme, k: &Kit, layer: &mut Vec<El>) -> El {
    let mut bar = row()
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
            .on_press(|s: &mut State| s.toggle_sidebar());
        bar = bar.child(sidebar).child(el().w(space::S1));
    }
    bar = bar.child(button("Open…", "open", t).on_press_tx(|s: &mut State, tx| s.request_open_dialog(tx)));
    let Some(doc) = &s.doc else { return bar.child(print_button(s, t)) };
    bar = bar
        .child(action_icon_button(&FLOPPY_DISK, "Save (Ctrl+S)", "save", s.dirty(), t, |s, _| s.request_save()))
        .child(action_icon_button(&FILE_ARROW_DOWN, "Save As… (Ctrl+Shift+S)", "save-as", true, t, |s, tx| {
            s.ask_save_as(tx)
        }))
        .child(print_button(s, t))
        .child(el().w(space::S1))
        .child(action_icon_button(&UNDO, "Undo (Ctrl+Z)", "undo", s.can_undo(), t, |s, tx| s.undo(tx)))
        .child(action_icon_button(&REDO, "Redo (Ctrl+Shift+Z)", "redo", s.can_redo(), t, |s, tx| s.redo(tx)))
        .child(
            text(doc.name.clone())
                .key("name")
                .font(type_::TITLE)
                .color(t.text)
                .truncate()
                .grow(1.0)
                .min_w(0.0)
                .ml(space::S1),
        );
    if s.copy_pending || s.mark_pending.is_some() {
        let left = s.missing_text().len();
        let doing = if s.copy_pending { "Copying" } else { "Marking" };
        bar = bar.child(
            text(format!("{doing}… {left} pages to go"))
                .key("copying")
                .font(type_::BODY)
                .color(t.text_secondary)
                .mr(space::S2),
        );
    }
    bar = bar
        .child(tool_button(s, Tool::Hand, &HAND, "Hand tool (H)", "hand", t))
        .child(tool_button(s, Tool::Select, &CURSOR_TEXT, "Select tool (V)", "select", t))
        .child(el().w(space::S1))
        .child(mark_buttons(s, t, k, layer))
        .child(el().w(space::S1))
        .child(view_mode_button(s, ViewMode::Continuous, &ROWS, "Continuous", "continuous", t))
        .child(view_mode_button(s, ViewMode::SinglePage, &FILE, "Single page", "singlepage", t))
        .child(el().w(space::S1))
        .child(action_icon_button(&ARROW_LEFT, "Back (Alt+Left)", "back", s.history.can_go_back(), t, |s, tx| {
            s.go_back(tx)
        }))
        .child(action_icon_button(
            &ARROW_RIGHT,
            "Forward (Alt+Right)",
            "forward",
            s.history.can_go_forward(),
            t,
            |s, tx| s.go_forward(tx),
        ))
        .child(el().w(space::S1))
        .child(
            glyph_button("‹", "Previous page", "prev", t)
                .on_press_tx(|s: &mut State, tx| s.go_to_page(s.page.saturating_sub(1), tx)),
        )
        .child(
            text(format!("{} / {}", s.page + 1, doc.pages.len()))
                .key("pageno")
                .font(type_::BODY)
                .color(t.text_secondary),
        )
        .child(glyph_button("›", "Next page", "next", t).on_press_tx(|s: &mut State, tx| s.go_to_page(s.page + 1, tx)))
        .child(el().w(space::S1))
        .child(glyph_button("−", "Zoom out", "zoomout", t).on_press_tx(|s: &mut State, tx| s.zoom_step(false, tx)))
        .child(
            text(format!("{:.0} %", s.zoom * 100.0))
                .key("zoom")
                .font(type_::BODY)
                .color(t.text_secondary)
                .min_w(44.0)
                .align(rune::Align::Center),
        )
        .child(glyph_button("+", "Zoom in", "zoomin", t).on_press_tx(|s: &mut State, tx| s.zoom_step(true, tx)))
        .child(fit_button(s, Fit::Width, "Fit width", "fitwidth", t))
        .child(fit_button(s, Fit::Height, "Fit height", "fitheight", t));
    bar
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
