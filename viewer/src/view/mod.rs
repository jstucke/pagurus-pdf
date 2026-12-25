//! The window's content: toolbar, then the sidebar (while it shows) beside the document (the
//! form view, or the message of a dynamic form that isn't supported, in place of the pages) with
//! placing mode's hint and the signature bar above it, or the empty state; over them, the open
//! comment card, the failure toast, and modal dialogs ("Open link?", save confirmation / unsaved
//! changes, the password, signing, the settings, "Trust this certificate?").

mod comment_card;
mod comment_list;
mod comment_menu;
mod dialog;
mod document;
mod failure_toast;
mod files;
mod form;
mod icons;
mod kit;
mod logo;
mod marks;
mod outline;
mod pages;
mod placing;
mod settings;
mod sidebar;
mod signature_bar;
mod signatures;
mod theme;
mod toolbar;

use rune::tok::{space, type_};
use rune::{Align, Cx, El, PointerButton, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit};

use crate::overlays::Modal;
use crate::state::{DocContent, State};

/// The tooltip row under a web address, on a web link and an outline entry.
const OPEN_AT_ONCE: &str = "Ctrl+click to open";

use comment_card::comment_card;
use dialog::{
    attach_dialog, form_message_dialog, link_dialog, password_dialog, repair_dialog, save_dialog, settings_dialog,
    sign_dialog, trust_signer_dialog,
};
use document::document;
use failure_toast::failure_toast;
use kit::kit;
#[cfg(test)]
pub(crate) use kit::kit as app_kit;
use logo::logo;
#[cfg(test)]
pub(crate) use logo::pixels as logo_pixels;
use placing::placing_bar;
use sidebar::sidebar;
use signature_bar::signature_bar;
#[cfg(test)]
pub(crate) use theme::theme as app_theme;
use theme::{HEADLINE, Theme, theme};
use toolbar::toolbar;

pub(crate) fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = theme(cx.system_dark());
    let k = kit(cx.system_dark());
    s.scale.set(cx.env().scale);
    // The sidebar's overlay (a thumbnail's context menu) goes over the card and the toast.
    let mut sidebar_layer = Vec::new();
    // So do the Mark menus, under the toolbar's button or on the document.
    let mut mark_layer = Vec::new();
    // The window's width, as the toolbar spans it.
    let bar_w = cx.layout_size("toolbar").map_or(f32::INFINITY, |[w, _]| w);
    let bar = toolbar(s, bar_w, &t, &k, &mut mark_layer);
    let body = match &s.doc {
        Some(doc) => {
            // The document takes the width the sidebar leaves; its viewport reports that, and
            // the fits follow.
            let mut main = row().key("main").w_full().grow(1.0).min_h(0.0);
            if s.sidebar_shown() {
                // The row is the window's width.
                let window_w = cx.layout_size("main").map_or(f32::INFINITY, |[w, _]| w);
                main = main.child(sidebar(s, window_w, &k, &t, &mut sidebar_layer));
            }
            let document = match &doc.content {
                DocContent::Form(fv) => form::form_document(s, fv, &k, &mut mark_layer),
                DocContent::UnsupportedForm(why) => unsupported_form(why, &t),
                DocContent::Pages => document(s, doc, &k, &mut mark_layer),
            };
            // Between the toolbar and the document, while they show: placing mode's hint, then the
            // signature bar.
            let bar = s.signature_bar().map(|b| signature_bar(b, &k, &t));
            let hint = s.placing_hint().map(|hint| placing_bar(hint, &k));
            main.child(col().key("docarea").grow(1.0).min_w(0.0).h_full().children(hint).children(bar).child(document))
        }
        None => empty(s, &k, &t),
    };
    // Overlays go in a layer over the content, which stays the same element whether one shows
    // or not, so its scroll position and focus stay too.
    let mut layer = Vec::new();
    comment_card(s, &k, &mut layer);
    if let Some(toast) = &s.failure_toast {
        failure_toast(&toast.content, &k, &mut layer);
    }
    layer.append(&mut sidebar_layer);
    layer.append(&mut mark_layer);
    // Over the toast: the dialogs are modal, one at a time; a form script's message waits for
    // the dialog showing.
    match s.overlays.modal() {
        Some(Modal::Link(address)) => link_dialog(address, &k, &mut layer),
        Some(Modal::Attach(prompt)) => attach_dialog(prompt, &k, &mut layer),
        Some(Modal::Repair(_)) => repair_dialog(&k, &mut layer),
        Some(Modal::Save(prompt)) => {
            if let Some(doc) = &s.doc {
                save_dialog(prompt, &doc.name, doc.edits.removes_content(), &k, &mut layer);
            }
        }
        Some(Modal::Password(dialog)) => password_dialog(dialog, &k, &mut layer),
        Some(Modal::Sign(dialog)) => sign_dialog(dialog, &k, &mut layer),
        Some(Modal::Settings(dialog)) => settings_dialog(dialog, (s.clock)().time, &k, &mut layer),
        Some(Modal::TrustSigner(certificate)) => trust_signer_dialog(certificate, &k, &mut layer),
        None => {
            if let Some(message) = s.per_doc.form_effects.current_message() {
                form_message_dialog(message, &k, &mut layer);
            }
        }
    }
    let content = col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(bar)
        .child(body)
        // The mouse's back and forward buttons, anywhere: nothing else takes them.
        .pointer_buttons([PointerButton::Back, PointerButton::Forward])
        .on_background_press_tx(|s: &mut State, tx| match tx.button() {
            PointerButton::Back => s.go_back(tx),
            PointerButton::Forward => s.go_forward(tx),
            _ => {}
        });
    // Window-wide handlers go on the window's root, which Rune gives the window's focus; a file
    // dropped onto the comment card in its layer opens too.
    rune_kit::root(content, layer)
        .accepts_extensions(&["pdf"])
        .on_drop_files(|s: &mut State, files, tx| {
            if s.dialog_open() {
                return;
            }
            if let Some(f) = files.first() {
                s.request_open_path(f.clone(), tx);
            }
        })
        .on_key_preview(|s: &mut State, e, tx| s.placing_key(e, tx))
        .on_key_up(|s: &mut State, e, _| s.space_up(e) || s.placing_key_up(e))
        .on_window_focus(|s: &mut State, focused, _| s.window_focus(focused))
}

/// A dynamic form that isn't supported, in place of its pages: that it isn't, `why` (what it
/// uses beyond the form view's subset), and where to fill it in.
fn unsupported_form(why: &str, t: &Theme) -> El {
    col()
        .key("form-unsupported")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .center()
        .gap(space::S3)
        .padding(space::S3)
        .child(
            text(crate::form::UNSUPPORTED_TITLE)
                .key("form-unsupported-title")
                .font(HEADLINE)
                .color(t.text)
                .wrap()
                .align(Align::Center)
                .max_w(560.0),
        )
        .child(
            text(why.to_string())
                .key("form-unsupported-why")
                .font(type_::BODY)
                .color(t.text)
                .wrap()
                .align(Align::Center)
                .max_w(560.0),
        )
        .child(
            text(crate::form::UNSUPPORTED_HINT)
                .key("form-unsupported-hint")
                .font(type_::BODY)
                .color(t.text_secondary)
                .wrap()
                .align(Align::Center)
                .max_w(560.0),
        )
}

/// No document open: the logo, what to do, a button that does it, and why the last open failed.
fn empty(s: &State, k: &Kit, t: &Theme) -> El {
    let mut c = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .center()
        .gap(space::S3)
        .child(logo(k.dark).mb(space::S3))
        .child(text("No document open").key("empty-title").font(HEADLINE).color(t.text))
        .child(
            text("Open a PDF, or drop one onto this window.")
                .key("empty-hint")
                .font(type_::BODY)
                .color(t.text_secondary),
        )
        .child(
            Button::new("Open…")
                .variant(ButtonVariant::Submit)
                .on_press_tx(State::request_open_dialog)
                .build(k)
                .key("empty-open")
                .help("Open… (Ctrl+O)")
                .mt(space::S2)
                // It would peek out from under a dialog; it keeps its place, and the focus.
                .layer_opacity(if s.dialog_open() { 0.0 } else { 1.0 }),
        );
    if let Some(err) = &s.error {
        c = c.child(text(err.clone()).key("error").font(type_::BODY).color(k.c.danger.fg).wrap().max_w(520.0));
    }
    c
}
