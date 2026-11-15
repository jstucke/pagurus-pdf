//! The toolbar: open, file name, copy progress, tools, view modes, page navigation, zoom.

use rune::tok::{self, radius, space, type_};
use rune::{El, Icon, el, icon, row, text};

use super::icons::{CURSOR_TEXT, FILE, HAND, ROWS};
use crate::TOOLBAR_H;
use crate::navigation::Fit;
use crate::state::State;
use crate::tool::Tool;
use crate::view_mode::ViewMode;

/// What every toolbar button shares: a rounded box 28 points high, lit on hover and press.
fn button_base(key: &str, t: &tok::Theme) -> El {
    el().key(key.to_string()).h(28.0).min_w(28.0).radius(radius::SM).center().hover(t.hover).press(t.press)
}

fn button(label: &str, key: &str, t: &tok::Theme) -> El {
    button_base(key, t).px(space::S2).child(text(label).font(type_::LABEL).color(t.text))
}

/// A button that draws `glyph`. `name` is its tooltip and accessible name, so a screen reader
/// says "Next page" where the button shows "›".
fn glyph_button(glyph: &str, name: &'static str, key: &str, t: &tok::Theme) -> El {
    button_base(key, t).px(space::S2).label_static(name).help(name).child(text(glyph).font(type_::LABEL).color(t.text).a11y_hidden())
}

/// Button `b` that toggles: drawn pressed, and checked for assistive tech, while `on`.
fn toggle(b: El, on: bool, t: &tok::Theme) -> El {
    let b = b.role("button").checked(on);
    if on { b.fill(t.control_off) } else { b }
}

/// An icon button, drawn pressed while `on`. `name` is its tooltip and accessible name.
fn icon_button(icon_: &'static Icon, name: &'static str, key: &str, on: bool, t: &tok::Theme) -> El {
    toggle(button_base(key, t).w(28.0).label_static(name).help(name).child(icon(icon_, 18.0).color(t.text)), on, t)
}

/// An icon button that chooses `tool`, drawn pressed while it's the current tool.
fn tool_button(s: &State, tool: Tool, icon_: &'static Icon, name: &'static str, key: &str, t: &tok::Theme) -> El {
    icon_button(icon_, name, key, s.current_tool() == tool, t).on_press(move |s: &mut State| s.tool = tool)
}

/// An icon button that chooses view mode `view_mode`, drawn pressed while it's the view mode.
fn view_mode_button(s: &State, view_mode: ViewMode, icon_: &'static Icon, name: &'static str, key: &str, t: &tok::Theme) -> El {
    icon_button(icon_, name, key, s.view_mode == view_mode, t).on_press_tx(move |s: &mut State, tx| s.set_view_mode(view_mode, tx))
}

/// A text button that turns on the automatic zoom `fit`, drawn pressed while it's on.
fn fit_button(s: &State, fit: Fit, label: &'static str, key: &str, t: &tok::Theme) -> El {
    toggle(button(label, key, t).label_static(label), s.fit == Some(fit), t).on_press(move |s: &mut State| s.set_fit(fit))
}

pub(super) fn toolbar(s: &State, t: &tok::Theme) -> El {
    let mut bar = row()
        .w_full()
        .h(TOOLBAR_H)
        .px(space::S3)
        .gap(space::S1)
        .center_y()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.separator)
        .child(button("Open…", "open", t).on_press_tx(|s: &mut State, tx| s.ask_open(tx)));
    let Some(doc) = &s.doc else { return bar };
    bar = bar
        .child(text(doc.name.clone()).key("name").font(type_::TITLE).color(t.text).truncate().grow(1.0).min_w(0.0).ml(space::S2))
        .child(if s.copy_pending {
            let left = s.missing_text().len();
            text(format!("Copying… {left} pages to go")).key("copying").font(type_::BODY).color(t.text_secondary).mr(space::S3)
        } else {
            el()
        })
        .child(tool_button(s, Tool::Hand, &HAND, "Hand tool (H)", "hand", t))
        .child(tool_button(s, Tool::Select, &CURSOR_TEXT, "Select tool (V)", "select", t))
        .child(el().w(space::S3))
        .child(view_mode_button(s, ViewMode::Continuous, &ROWS, "Continuous", "continuous", t))
        .child(view_mode_button(s, ViewMode::SinglePage, &FILE, "Single page", "singlepage", t))
        .child(el().w(space::S3))
        .child(glyph_button("‹", "Previous page", "prev", t).on_press_tx(|s: &mut State, tx| s.go_to_page(s.page.saturating_sub(1), tx)))
        .child(text(format!("{} / {}", s.page + 1, doc.pages.len())).key("pageno").font(type_::BODY).color(t.text_secondary))
        .child(glyph_button("›", "Next page", "next", t).on_press_tx(|s: &mut State, tx| s.go_to_page(s.page + 1, tx)))
        .child(el().w(space::S3))
        .child(glyph_button("−", "Zoom out", "zoomout", t).on_press_tx(|s: &mut State, tx| s.zoom_step(false, tx)))
        .child(text(format!("{:.0} %", s.zoom * 100.0)).key("zoom").font(type_::BODY).color(t.text_secondary).min_w(48.0).align(rune::Align::Center))
        .child(glyph_button("+", "Zoom in", "zoomin", t).on_press_tx(|s: &mut State, tx| s.zoom_step(true, tx)))
        .child(fit_button(s, Fit::Width, "Fit width", "fitwidth", t))
        .child(fit_button(s, Fit::Height, "Fit height", "fitheight", t));
    bar
}
