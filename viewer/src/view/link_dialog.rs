//! The "Open link?" dialog, which asks before a web link opens outside the viewer: the whole
//! address (wrapped, never shortened, so the reader sees where it really goes), how to skip
//! the question, and Cancel and Open. Open is the default (Enter) and has the focus (Space);
//! Esc, the close button and a click outside cancel.

use pdfcore::WebAddress;
use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit};

use crate::state::State;

/// Adds the dialog asking about `address` to `layer`.
pub(super) fn link_dialog(address: &WebAddress, k: &Kit, layer: &mut Vec<El>) {
    let body = col()
        .w_full()
        .px(16.0)
        .gap(8.0)
        .child(
            text(address.as_str())
                .key("openlink-address")
                .font(k.ty.body)
                .color(k.c.text_base)
                .wrap_anywhere()
                .w_full(),
        )
        .child(
            text("Ctrl+click opens links without asking.")
                .key("openlink-hint")
                .font(k.ty.body)
                .color(k.c.text_muted)
                .wrap()
                .w_full(),
        );
    let actions = row()
        .w_full()
        .padding(16.0)
        .gap(8.0)
        .justify_end()
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .on_press(State::cancel_asked_link)
                .build(k)
                .key("openlink-cancel"),
        )
        .child(
            Button::new("Open")
                .variant(ButtonVariant::Submit)
                .on_press(State::open_asked_link)
                .build(k)
                .key("openlink-open")
                .default_button()
                .focusable(true)
                .autofocus(),
        );
    Dialog::new("openlink", "Open link?")
        .fit()
        .open(true)
        .on_close(State::cancel_asked_link)
        .child(body)
        .child(actions)
        .build(k, layer);
}
