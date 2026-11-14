//! The window's content: toolbar, then the document or the empty state.

mod document;
mod icons;
mod toolbar;

use rune::tok::{self, space, type_};
use rune::{Color, Cx, El, col, text};

use crate::state::State;
use document::document;
use toolbar::toolbar;

pub(crate) fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = tok::theme(cx.system_dark());
    s.scale.set(cx.env().scale);
    let body = match &s.doc {
        Some(doc) => document(s, doc),
        None => empty(s, &t),
    };
    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(toolbar(s, &t))
        .child(body)
        .on_key_up(|s: &mut State, e, _| s.on_key_up(e))
        // Space's release goes to another window then, so the hold ends here. A drag under way
        // gets its release from Rune.
        .on_window_focus(|s: &mut State, focused, _| s.space_held &= focused)
        .accepts_extensions(&["pdf"])
        .on_drop_files(|s: &mut State, files, tx| {
            if let Some(f) = files.first() {
                s.open(f, Some(tx));
            }
        })
}

fn empty(s: &State, t: &tok::Theme) -> El {
    let mut c = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .center()
        .gap(space::S3)
        .child(text("No document open").font(type_::TITLE).color(t.text))
        .child(text("Click Open… (Ctrl+O), or drop a PDF onto this window.").font(type_::BODY).color(t.text_secondary));
    if let Some(err) = &s.error {
        c = c.child(text(err.clone()).key("error").font(type_::BODY).color(Color { r: 0.9, g: 0.3, b: 0.3, a: 1.0 }).wrap().max_w(520.0));
    }
    c
}
