//! The toolbar: open, file name, copy progress, tools, page navigation, zoom.

use rune::tok::{self, radius, space, type_};
use rune::{El, Icon, el, icon, row, text};

use super::icons::{CURSOR_TEXT, HAND};
use crate::TOOLBAR_H;
use crate::state::State;
use crate::tool::Tool;

fn button(label: &str, key: &str, t: &tok::Theme) -> El {
    el().key(key.to_string())
        .h(28.0)
        .min_w(28.0)
        .px(space::S2)
        .radius(radius::SM)
        .center()
        .hover(t.hover)
        .press(t.press)
        .child(text(label).font(type_::LABEL).color(t.text))
}

/// An icon button that chooses `tool`, drawn pressed while it's the current tool. `name` is its
/// tooltip and accessible name.
fn tool_button(s: &State, tool: Tool, icon_: &'static Icon, name: &'static str, key: &str, t: &tok::Theme) -> El {
    let on = s.current_tool() == tool;
    let mut b = el()
        .key(key.to_string())
        .role("button")
        .label_static(name)
        .help(name)
        .checked(on)
        .size(28.0, 28.0)
        .radius(radius::SM)
        .center()
        .hover(t.hover)
        .press(t.press)
        .child(icon(icon_, 18.0).color(t.text))
        .on_press(move |s: &mut State| s.tool = tool);
    if on {
        b = b.fill(t.control_off);
    }
    b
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
        .child(button("‹", "prev", t).on_press_tx(|s: &mut State, tx| s.go_to_page(s.page.saturating_sub(1), tx)))
        .child(text(format!("{} / {}", s.page + 1, doc.pages.len())).key("pageno").font(type_::BODY).color(t.text_secondary))
        .child(button("›", "next", t).on_press_tx(|s: &mut State, tx| s.go_to_page(s.page + 1, tx)))
        .child(el().w(space::S3))
        .child(button("−", "zoomout", t).on_press_tx(|s: &mut State, tx| s.zoom_step(false, tx)))
        .child(text(format!("{:.0} %", s.zoom * 100.0)).key("zoom").font(type_::BODY).color(t.text_secondary).min_w(48.0).align(rune::Align::Center))
        .child(button("+", "zoomin", t).on_press_tx(|s: &mut State, tx| s.zoom_step(true, tx)))
        .child(button("Fit width", "fit", t).on_press(|s: &mut State| {
            s.fit = true;
            s.fit_zoom();
        }));
    bar
}
