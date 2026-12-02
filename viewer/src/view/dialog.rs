//! Modal dialogs built on `rune_kit::Dialog`, `Button` and `TextInput` (ADR 0001: all `Dialog`
//! usage stays in one module so it can be swapped cleanly):
//! - "Open link?": asks before a web link opens outside the viewer, showing the whole address
//!   unshortened with Cancel and Open (default).
//! - Save confirmation: warns before the first in-place overwrite in a session and/or before
//!   modifying an approval-signed document, with Cancel, Save As…, and Save (default).
//! - "Attach files?": asks before files of more than [`crate::attach::ASK_ABOVE`] (50 MB)
//!   together are attached, with Cancel and Attach (default).
//! - Unsaved changes: Save / Discard / Cancel when closing or opening another file while dirty,
//!   folding any unacknowledged overwrite or signed-document note into the same modal.
//! - "Password required": asks for a password-protected document's password in a secure field,
//!   with Cancel and Open (default, disabled while the field is empty).

use pdfcore::WebAddress;
use rune::{El, TextEdit, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit, TextInput};

use crate::attach::AttachPrompt;
use crate::password::{PasswordPrompt, WRONG_PASSWORD};
use crate::save::{SavePrompt, signed_save_note};
use crate::state::State;

fn cancel_button(key: &str, on_press: fn(&mut State), k: &Kit) -> El {
    Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(on_press).build(k).key(key.to_string())
}

fn primary_button(label: &str, key: &str, on_press: fn(&mut State, &mut Tx), k: &Kit) -> El {
    Button::new(label)
        .variant(ButtonVariant::Submit)
        .on_press_tx(on_press)
        .build(k)
        .key(key.to_string())
        .default_button()
        .focusable(true)
        .autofocus()
}

/// Adds the "Open link?" dialog asking about `address` to `layer`.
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
        .child(cancel_button("openlink-cancel", State::cancel_asked_link, k))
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

/// Adds the "Attach files?" dialog asking about `prompt` to `layer`.
pub(super) fn attach_dialog(prompt: &AttachPrompt, k: &Kit, layer: &mut Vec<El>) {
    let body = col().w_full().px(16.0).child(
        text("The document will grow by about that much.")
            .key("attachprompt-body")
            .font(k.ty.body)
            .color(k.c.text_base)
            .wrap()
            .w_full(),
    );
    let actions = row()
        .w_full()
        .padding(16.0)
        .gap(8.0)
        .justify_end()
        .child(cancel_button("attachprompt-cancel", State::cancel_attach_prompt, k))
        .child(primary_button("Attach", "attachprompt-attach", State::confirm_attach_prompt, k));
    Dialog::new("attachprompt", prompt.question())
        .fit()
        .open(true)
        .on_close(State::cancel_attach_prompt)
        .child(body)
        .child(actions)
        .build(k, layer);
}

/// Adds the dialog asking for the password of `prompt`'s document to `layer`; `typed` is what its
/// field holds.
pub(super) fn password_dialog(prompt: &PasswordPrompt, typed: &TextEdit, k: &Kit, layer: &mut Vec<El>) {
    let question = format!("“{}” is password-protected. Enter its password to open it.", prompt.name());
    let mut body = col()
        .w_full()
        .px(16.0)
        .gap(8.0)
        .child(text(question).key("password-body").font(k.ty.body).color(k.c.text_base).wrap_anywhere().w_full())
        .child(
            TextInput::new(typed)
                .secure()
                .label("Password")
                .description(if prompt.wrong { WRONG_PASSWORD } else { "" })
                .invalid(prompt.wrong)
                .width(None)
                .on_edit(|s: &mut State| &mut s.password_text)
                .build(k)
                .key("password-field"),
        );
    if prompt.wrong {
        body =
            body.child(text(WRONG_PASSWORD).key("password-wrong").font(k.ty.body).color(k.c.danger.fg).wrap().w_full());
    }
    let actions = row()
        .w_full()
        .padding(16.0)
        .gap(8.0)
        .justify_end()
        .child(cancel_button("password-cancel", State::close_password_prompt, k))
        .child(
            Button::new("Open")
                .variant(ButtonVariant::Submit)
                .disabled(typed.text.is_empty())
                .on_press_tx(State::submit_password)
                .build(k)
                .key("password-open")
                // Enter in the field presses it.
                .default_button(),
        );
    Dialog::new("password", "Password required")
        .fit()
        .open(true)
        .on_close(State::close_password_prompt)
        .child(body)
        .child(actions)
        .build(k, layer);
}

/// Adds the save or unsaved-changes modal `prompt` for document `name` to `layer`; a signed
/// document's note mentions removed content when `edits_remove_content`.
pub(super) fn save_dialog(prompt: &SavePrompt, name: &str, edits_remove_content: bool, k: &Kit, layer: &mut Vec<El>) {
    let (title, body_text, signed_note) = match prompt {
        SavePrompt::Overwrite { overwrite_note: true, signed_note } => {
            ("Overwrite file?", Some(format!("Saving will overwrite {name}.")), *signed_note)
        }
        SavePrompt::Overwrite { overwrite_note: false, signed_note } => ("Save signed document?", None, *signed_note),
        SavePrompt::Unsaved { overwrite_note, signed_note, .. } => {
            let body = if *overwrite_note {
                format!("{name} has unsaved changes. Saving will overwrite the original file.")
            } else {
                format!("{name} has unsaved changes.")
            };
            ("Save changes?", Some(body), *signed_note)
        }
    };

    let mut body = col().w_full().px(16.0).gap(8.0);
    if let Some(body_text) = body_text {
        body = body.child(text(body_text).key("saveprompt-body").font(k.ty.body).color(k.c.text_base).wrap().w_full());
    }
    if signed_note {
        let color = if matches!(prompt, SavePrompt::Overwrite { overwrite_note: false, .. }) {
            k.c.text_base
        } else {
            k.c.text_muted
        };
        body = body.child(
            text(signed_save_note(edits_remove_content))
                .key("saveprompt-signed")
                .font(k.ty.body)
                .color(color)
                .wrap()
                .w_full(),
        );
    }

    let cancel_btn = cancel_button("saveprompt-cancel", State::cancel_save_prompt, k);
    let save_btn = primary_button("Save", "saveprompt-save", State::confirm_save_prompt, k);

    let actions = match prompt {
        SavePrompt::Overwrite { .. } => row()
            .w_full()
            .padding(16.0)
            .gap(8.0)
            .justify_end()
            .child(cancel_btn)
            .child(
                Button::new("Save As…")
                    .variant(ButtonVariant::Neutral)
                    .on_press_tx(State::ask_save_as)
                    .build(k)
                    .key("saveprompt-save-as"),
            )
            .child(save_btn),
        SavePrompt::Unsaved { .. } => row()
            .w_full()
            .padding(16.0)
            .gap(8.0)
            .child(
                Button::new("Discard")
                    .variant(ButtonVariant::Danger)
                    .on_press_tx(State::discard_save_prompt)
                    .build(k)
                    .key("saveprompt-discard"),
            )
            .child(el().grow(1.0))
            .child(cancel_btn)
            .child(save_btn),
    };

    Dialog::new("saveprompt", title)
        .fit()
        .open(true)
        .on_close(State::cancel_save_prompt)
        .child(body)
        .child(actions)
        .build(k, layer);
}
