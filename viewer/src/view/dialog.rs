//! Modal dialogs built on `rune_kit::Dialog` and `rune_kit::Button` (ADR 0001: all `Dialog`
//! usage stays in one module so it can be swapped cleanly):
//! - A form's message: what a form's script shows (`app.alert`, `xfa.host.messageBox`), with
//!   its title (or "Form message") and OK.
//! - "Open link?": asks before a web link opens outside the viewer, showing the whole address
//!   unshortened with Cancel and Open (default).
//! - Save confirmation: warns before the first in-place overwrite in a session and/or before
//!   modifying an approval-signed document, with Cancel, Save As…, and Save (default).
//! - "Attach files?": asks before files of more than [`crate::attach::ASK_ABOVE`] (50 MB)
//!   together are attached, with Cancel and Attach (default).
//! - "Repair file?": asks before the first change to a damaged document that has to be repaired
//!   for it, with Cancel and Repair and edit (default).
//! - Unsaved changes: Save / Discard / Cancel when closing or opening another file while dirty,
//!   folding any unacknowledged overwrite or signed-document note into the same modal.
//! - "Password required": asks for a password-protected document's password in a secure field,
//!   with Cancel and Open (default, disabled while the field is empty). "Owner password required"
//!   is the same with Unlock, before printing a document whose permissions forbid it, and "Unlock
//!   NAME.p12" for the file with the signing identity, in place of the Sign dialog.
//! - "Sign document": asks for the .p12 file with the signing identity, and an optional reason,
//!   location and contact; while the file needs its password, "Unlock…" asks for that; once it's
//!   open, it shows the certificate and its default button says "Sign as NAME…" (see `sign`).
//!   Taller than the window, its middle scrolls.
//! - "Sign with deleted content?": asks in its place before signing a file that deleted content
//!   stays in, with Cancel (back to it) and Sign anyway (default).
//! - "Settings": its sections (see `view::settings`), and Close (default), as every change takes
//!   effect at once.
//! - "Import from the system": the issuers' certificates added to this computer, in its place, with
//!   Import… and Back (default), to the Settings.
//! - "Trust this certificate?": asks in the place of either before importing a certificate, and on its own
//!   before trusting the certificate of a signature's signer, with what to compare, Trust and Cancel (default).

use std::time::SystemTime;

use pdfcore::{TrustedCertificate, TrustedKind, WebAddress};
use rune::{Color, El, TextEdit, Tx, col, el, row, text, text_input};
use rune_kit::{Button, ButtonVariant, Dialog, Kit, popover};

use super::settings::{Section, section, system_certificates};
use crate::attach::AttachPrompt;
use crate::password::PasswordDialog;
use crate::save::{SavePrompt, file_name, signed_save_note};
use crate::settings_dialog::{SettingsDialog, SystemList};
use crate::sign::{IdentityState, SignDialog, SignText, one_line};
use crate::signature_list::utc_date;
use crate::state::State;

/// Dialog `key`, open and as high as what's in it, to fill and build; Esc and its close button do
/// `on_close`, and so does a click beside it unless told otherwise.
fn open_dialog(key: &str, title: impl Into<String>, on_close: fn(&mut State)) -> Dialog {
    Dialog::new(key, title).fit().open(true).on_close(on_close)
}

/// The column with what a dialog says and asks for.
fn body() -> El {
    col().w_full().px(16.0).gap(8.0)
}

/// The row of buttons under it, at its right.
fn actions() -> El {
    row().w_full().padding(16.0).gap(8.0).justify_end()
}

/// What a dialog says: `what`, over as many lines as it takes.
fn says(key: &str, what: impl Into<String>, k: &Kit) -> El {
    text(what).key(key).font(k.ty.body).color(k.c.text_base).wrap().w_full()
}

fn cancel_button(key: &str, on_press: fn(&mut State), k: &Kit) -> El {
    Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(on_press).build(k).key(key)
}

/// The look of a dialog's default button that can be disabled: in the accent only once it can be
/// pressed, as white on the faded accent can't be read.
fn submit_look(enabled: bool) -> ButtonVariant {
    if enabled { ButtonVariant::Submit } else { ButtonVariant::Neutral }
}

/// A dialog's default button, for one that can always be pressed; it has the focus as the dialog opens.
fn primary_button(label: &str, key: &str, on_press: impl Fn(&mut State, &mut Tx) + 'static, k: &Kit) -> El {
    Button::new(label)
        .variant(ButtonVariant::Submit)
        .on_press_tx(on_press)
        .build(k)
        .key(key)
        .default_button()
        .focusable(true)
        .autofocus()
}

/// A one-line text field of a dialog, editing `typed`; in the error look if `invalid`.
///
/// Rune's own field, not rune-kit's, which can't be what the dialog focuses: a click beside it
/// would move the focus to the close button.
fn dialog_field(typed: &TextEdit, invalid: bool, k: &Kit) -> El {
    let ring = match (invalid, typed.focused) {
        (true, _) => k.c.danger.fg,
        (false, true) => k.c.border_focus,
        (false, false) => k.c.border_base,
    };
    text_input(typed, k.ty.ui_compact)
        .single_line()
        .invalid(invalid)
        .w_full()
        .px(8.0)
        .py(6.0)
        .radius(k.radius.md)
        .fill(k.c.bg_base)
        .outline(1.0, 0.0, ring)
        .color(k.c.text_base)
        .caret(k.c.text_base, k.selection())
}

/// Adds the "Open link?" dialog asking about `address` to `layer`.
pub(super) fn link_dialog(address: &WebAddress, k: &Kit, layer: &mut Vec<El>) {
    let body = body()
        .child(says("openlink-address", address.as_str(), k).wrap_anywhere())
        .child(says("openlink-hint", "Ctrl+click opens links without asking.", k).color(k.c.text_muted));
    let open = primary_button("Open", "openlink-open", |s, _| s.open_asked_link(), k);
    let actions = actions().child(cancel_button("openlink-cancel", State::cancel_asked_link, k)).child(open);
    open_dialog("openlink", "Open link?", State::cancel_asked_link).child(body).child(actions).build(k, layer);
}

/// Adds the dialog showing a form script's `message` to `layer`.
pub(super) fn form_message_dialog(message: &xfa::Message, k: &Kit, layer: &mut Vec<El>) {
    let body = body().child(says("formmessage-text", message.text.as_str(), k));
    let actions = actions().child(primary_button("OK", "formmessage-ok", |s, _| s.close_form_message(), k));
    let title = if message.title.trim().is_empty() { "Form message" } else { message.title.as_str() };
    open_dialog("formmessage", title, State::close_form_message).child(body).child(actions).build(k, layer);
}

/// Adds the "Attach files?" dialog asking about `prompt` to `layer`.
pub(super) fn attach_dialog(prompt: &AttachPrompt, k: &Kit, layer: &mut Vec<El>) {
    let body = body().child(says("attachprompt-body", "The document will grow by about that much.", k));
    let actions = actions()
        .child(cancel_button("attachprompt-cancel", State::cancel_attach_prompt, k))
        .child(primary_button("Attach", "attachprompt-attach", State::confirm_attach_prompt, k));
    open_dialog("attachprompt", prompt.question(), State::cancel_attach_prompt)
        .child(body)
        .child(actions)
        .build(k, layer);
}

/// Adds the "Repair file?" dialog to `layer`.
pub(super) fn repair_dialog(k: &Kit, layer: &mut Vec<El>) {
    let body = body()
        .child(says("repairprompt-body", "This file is damaged. Its index doesn't match its contents.", k))
        .child(says(
            "repairprompt-what",
            "Pagurus PDF can rebuild it, but some content may be missing or outdated. Check the pages before you save.",
            k,
        ));
    let repair = primary_button("Repair and edit", "repairprompt-repair", State::confirm_repair, k);
    let actions = actions().child(cancel_button("repairprompt-cancel", State::cancel_repair, k)).child(repair);
    open_dialog("repairprompt", "Repair file?", State::cancel_repair).child(body).child(actions).build(k, layer);
}

/// Adds the password dialog `dialog` to `layer`.
pub(super) fn password_dialog(dialog: &PasswordDialog, k: &Kit, layer: &mut Vec<El>) {
    let PasswordDialog { prompt, text: typed } = dialog;
    let mut body = body().child(says("password-body", prompt.question(), k).wrap_anywhere()).child(
        dialog_field(typed, prompt.wrong, k)
            .key("password-field")
            .secure()
            .autofocus()
            // What's typed now would be gone if the password being tried is wrong.
            .read_only(prompt.trying)
            .label("Password")
            .description(if prompt.wrong { prompt.wrong_text() } else { "" })
            .on_edit(|s: &mut State| s.overlays.password_text_mut()),
    );
    if prompt.wrong {
        body = body.child(says("password-wrong", prompt.wrong_text(), k).color(k.c.danger.fg));
    }
    let ready = !typed.text.is_empty() && !prompt.trying;
    let actions = actions().child(cancel_button("password-cancel", State::close_password_prompt, k)).child(
        Button::new(prompt.submit_label())
            .variant(submit_look(ready))
            .disabled(!ready)
            .on_press_tx(State::submit_password)
            .build(k)
            .key("password-submit")
            // Enter in the field presses it.
            .default_button(),
    );
    open_dialog("password", prompt.title(), State::close_password_prompt)
        .click_outside(prompt.click_outside_closes())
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

    let mut body = body();
    if let Some(body_text) = body_text {
        body = body.child(says("saveprompt-body", body_text, k));
    }
    if signed_note {
        let color = if matches!(prompt, SavePrompt::Overwrite { overwrite_note: false, .. }) {
            k.c.text_base
        } else {
            k.c.text_muted
        };
        body = body.child(says("saveprompt-signed", signed_save_note(edits_remove_content), k).color(color));
    }

    let cancel_btn = cancel_button("saveprompt-cancel", State::cancel_save_prompt, k);
    let save_btn = primary_button("Save", "saveprompt-save", State::confirm_save_prompt, k);

    let actions = match prompt {
        SavePrompt::Overwrite { .. } => actions()
            .child(cancel_btn)
            .child(
                Button::new("Save As…")
                    .variant(ButtonVariant::Neutral)
                    .on_press_tx(State::ask_save_as)
                    .build(k)
                    .key("saveprompt-save-as"),
            )
            .child(save_btn),
        SavePrompt::Unsaved { .. } => actions()
            .child(
                Button::new("Discard")
                    .variant(ButtonVariant::Danger)
                    .on_press_tx(State::discard_save_prompt)
                    .build(k)
                    .key("saveprompt-discard"),
            )
            // Discard is at the left, apart from the others.
            .child(el().grow(1.0))
            .child(cancel_btn)
            .child(save_btn),
    };

    open_dialog("saveprompt", title, State::cancel_save_prompt).child(body).child(actions).build(k, layer);
}

/// How wide a dialog's column of labels is, in points.
const LABELS_W: f32 = 72.0;

/// A line of a dialog: its `label`, and the `content` it shows beside it, which assistive
/// technology reads out with it.
fn labeled_line(label: &'static str, content: El, k: &Kit) -> El {
    row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(text(label).font(k.ty.body).color(k.c.text_muted).w(LABELS_W).a11y_hidden())
        .child(content.grow(1.0).min_w(0.0))
}

/// Adds the question whether to sign though deleted content stays in the file to `layer`.
fn sign_deleted_dialog(k: &Kit, layer: &mut Vec<El>) {
    let body = body()
        .child(says("signdeleted-body", "Deleted pages and comments stay recoverable in the signed copy.", k))
        .child(
            says("signdeleted-why", "They can't be removed later, as that would break the signature.", k)
                .color(k.c.text_muted),
        );
    let actions = actions()
        .child(cancel_button("signdeleted-cancel", State::back_to_sign_dialog, k))
        .child(primary_button("Sign anyway", "signdeleted-sign", State::sign_anyway, k));
    open_dialog("signdeleted", "Sign with deleted content?", State::back_to_sign_dialog)
        .child(body)
        .child(actions)
        .build(k, layer);
}

/// Adds the Sign dialog `dialog` to `layer`, or what shows in its place: the password dialog for
/// its file, or the question it asks before signing.
pub(super) fn sign_dialog(dialog: &SignDialog, k: &Kit, layer: &mut Vec<El>) {
    if dialog.asks_about_deleted() {
        return sign_deleted_dialog(k, layer);
    }
    if let Some(password) = dialog.password() {
        return password_dialog(password, k, layer);
    }
    let line = |label: &'static str, content: El| labeled_line(label, content, k);

    let name = dialog.file().map_or_else(|| "No file chosen".to_string(), |path| one_line(&file_name(path)));
    let label = format!("File: {name}");
    let mut name = text(name).key("sign-file").label(label).font(k.ty.body).truncate().grow(1.0).min_w(0.0);
    name = match dialog.file() {
        Some(path) => name.color(k.c.text_base).help(path.display().to_string()),
        None => name.color(k.c.text_muted),
    };
    let mut choose = Button::new("Choose…")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(State::ask_identity_file)
        .build(k)
        .key("sign-choose")
        .label("Choose the file with the signing identity…")
        .press_on_return();
    if dialog.identity_state() == IdentityState::None {
        choose = choose.autofocus();
    }
    let mut body = body()
        .key("sign-body")
        // Room for the fields' outlines inside the part that scrolls.
        .py(2.0)
        .child(line("File", row().gap(8.0).center_y().child(name).child(choose)));
    let state = dialog.identity_state();
    if let IdentityState::Opening | IdentityState::Locked = state {
        let locked = state == IdentityState::Locked;
        let status = if locked { "Locked with a password" } else { "Opening the file…" };
        let mut status = text(status)
            .key("sign-locked")
            .label(format!("Certificate: {status}"))
            .font(k.ty.body)
            .color(k.c.text_muted)
            .grow(1.0)
            .min_w(0.0);
        if !locked {
            // It has the keys while the file is opened, so that a password typed too early
            // neither lands in a field that shows it nor presses a button.
            status = status.focusable(true).tab_index(-1).no_focus_ring().autofocus();
        }
        let mut content = row().gap(8.0).center_y().child(status);
        if locked {
            content = content.child(
                Button::new("Unlock…")
                    .variant(ButtonVariant::Neutral)
                    .on_press(State::ask_identity_password)
                    .build(k)
                    .key("sign-unlock")
                    .press_on_return()
                    .autofocus(),
            );
        }
        body = body.child(line("Certificate", content));
    }
    if let Some(error) = dialog.error() {
        body = body.child(says("sign-error", error, k).wrap_anywhere().color(k.c.danger.fg));
    }
    if let Some((signer, warning)) = dialog.signer() {
        let c = &signer.certificate;
        for (label, what, key) in [
            ("Subject", c.subject.clone(), "sign-subject"),
            ("Issuer", c.issuer.clone(), "sign-issuer"),
            ("Valid to", utc_date(c.valid_to), "sign-valid"),
        ] {
            let what = says(key, what.clone(), k).wrap_anywhere().label(format!("{label}: {what}"));
            body = body.child(line(label, what).items_start());
        }
        if let Some(warning) = warning {
            body = body.child(says("sign-warning", warning, k).wrap_anywhere().color(k.c.warning.fg));
        }
    }
    for which in SignText::ALL {
        let (label, key) = match which {
            SignText::Reason => ("Reason", "sign-reason"),
            SignText::Location => ("Location", "sign-location"),
            SignText::Contact => ("Contact", "sign-contact"),
        };
        let field = dialog_field(dialog.text(which), false, k)
            .key(key)
            .placeholder("Optional", k.c.text_muted)
            .label(label)
            .on_edit(move |s: &mut State| s.sign_text_mut(which));
        body = body.child(line(label, field));
    }
    let open = dialog.signer().is_some();
    let sign_label = dialog.sign_label();
    let mut sign = Button::new(sign_label.clone())
        // Cut where a long name would push Cancel out of the dialog.
        .label_with(|font, ink| text(sign_label).font(font).color(ink).truncate())
        .variant(submit_look(open))
        .disabled(!open)
        .on_press_tx(State::request_signature)
        .build(k)
        .key("sign-submit")
        .shrink()
        .min_w(0.0)
        .default_button();
    if open {
        sign = sign.focusable(true).autofocus();
    }
    let actions = actions().child(cancel_button("sign-cancel", State::cancel_signing, k)).child(sign);
    open_dialog("sign", "Sign document", State::cancel_signing)
        // A click beside it would throw away what was entered.
        .click_outside(false)
        .child(popover::fit_scroll(body))
        .child(actions)
        .build(k, layer);
}

/// Adds the question whether to trust `certificate`, to be imported in the Settings, to `layer`.
fn trust_import_dialog(certificate: &TrustedCertificate, k: &Kit, layer: &mut Vec<El>) {
    let means = match certificate.kind() {
        TrustedKind::Issuer => "Everyone with a certificate issued under it will show as verified.",
        TrustedKind::Signer => "It's a signer's certificate, not an issuer's: only its signer will show as verified.",
    };
    let means = if certificate.can_verify() {
        (means, k.c.text_base)
    } else {
        (
            "Trusting it will verify nobody: it isn't meant for signing documents, has limits or an algorithm that \
             can't be checked, or is no longer safe.",
            k.c.warning.fg,
        )
    };
    trust_dialog(certificate, means, State::confirm_trust, State::cancel_trust, k, layer);
}

/// Adds the question whether to trust `certificate`, a signature's signer's, to `layer`.
pub(super) fn trust_signer_dialog(certificate: &TrustedCertificate, k: &Kit, layer: &mut Vec<El>) {
    // It may be a CA's: then it still isn't trusted as an issuer's.
    let means = "Signatures made with it while it was valid will show as verified, but not those made with certificates \
         issued under it.";
    trust_dialog(
        certificate,
        (means, k.c.text_base),
        State::confirm_trust_signer,
        State::cancel_trust_signer,
        k,
        layer,
    );
}

/// Adds the question whether to trust `certificate` to `layer`, saying what that `means`, in its
/// color; Trust and Cancel do `trust` and `cancel`. Cancel is its default: trusting one unread would
/// verify whoever made it.
fn trust_dialog(
    certificate: &TrustedCertificate,
    (means, means_color): (&str, Color),
    trust: fn(&mut State, &mut Tx),
    cancel: fn(&mut State),
    k: &Kit,
    layer: &mut Vec<El>,
) {
    let compare = match certificate.kind() {
        TrustedKind::Issuer => "Only trust it if its fingerprint is the one the issuer published.",
        TrustedKind::Signer => "Only trust it if you compared the fingerprint with the signer.",
    };
    let c = certificate.details();
    let mut names = body();
    for (label, what, key) in [
        ("Subject", c.subject, "trust-subject"),
        ("Issuer", c.issuer, "trust-issuer"),
        ("Valid", format!("{} to {}", utc_date(c.valid_from), utc_date(c.valid_to)), "trust-valid"),
    ] {
        let read_out = format!("{label}: {what}");
        names = names.child(labeled_line(label, says(key, what, k).wrap_anywhere().label(read_out), k).items_start());
    }
    // In two lines, each of 16 bytes, so that it can be compared piece by piece.
    let fingerprint = certificate.fingerprint();
    let (first, second) = fingerprint.split_at(16 * 3);
    let fingerprint_lines = says("trust-fingerprint", format!("{}\n{second}", first.trim_end_matches(':')), k)
        .wrap_anywhere()
        .font(k.ty.mono)
        .label(format!("SHA-256 fingerprint: {fingerprint}"))
        .selectable(true);
    let compared = body()
        .pt(8.0)
        .child(
            col()
                .w_full()
                .child(text("SHA-256 fingerprint").font(k.ty.body).color(k.c.text_muted).a11y_hidden())
                .child(fingerprint_lines),
        )
        .child(says("trust-means", means, k).wrap_anywhere().color(means_color))
        .child(says("trust-compare", compare, k).wrap_anywhere());
    let actions = actions()
        .child(
            Button::new("Trust")
                .variant(ButtonVariant::Neutral)
                .on_press_tx(trust)
                .build(k)
                .key("trust-confirm")
                .press_on_return(),
        )
        .child(primary_button("Cancel", "trust-cancel", move |s, _| cancel(s), k));
    open_dialog("trust", "Trust this certificate?", cancel)
        // The second click of a double-click on what asked falls beside it.
        .click_outside(false)
        // Only these scroll: whoever made the certificate chose its names, and long ones must not push
        // what to compare out of view.
        .child(popover::fit_scroll(names).key("trust-names"))
        .child(compared)
        .child(actions)
        .build(k, layer);
}

/// Adds the system's certificates `list`, to import one, to `layer`, as it is at `now`.
fn system_dialog(list: &SystemList, now: SystemTime, k: &Kit, layer: &mut Vec<El>) {
    let mut back = Button::new("Back")
        .variant(ButtonVariant::Submit)
        .on_press(State::close_system_certificates)
        .build(k)
        .key("system-back")
        .default_button()
        .focusable(true);
    if list.selected().is_none() {
        back = back.autofocus();
    }
    open_dialog("system", "Import from the system", State::close_system_certificates)
        // As in `trust_dialog`.
        .click_outside(false)
        .child(body().shrink().min_h(0.0).child(system_certificates(list, now, k)))
        .child(actions().child(back))
        .build(k, layer);
}

/// Adds the Settings dialog `dialog` to `layer`, as it is at `now`, or what shows in its
/// place: the system's certificates, or the question whether to trust one.
pub(super) fn settings_dialog(dialog: &SettingsDialog, now: SystemTime, k: &Kit, layer: &mut Vec<El>) {
    if let Some(certificate) = dialog.asks_to_trust() {
        return trust_import_dialog(certificate, k, layer);
    }
    if let Some(list) = dialog.system() {
        return system_dialog(list, now, k, layer);
    }
    // One under the other while there's one; tabs of them once there are more.
    let sections = Section::ALL.map(|which| section(which, dialog, now, k));
    let actions = actions().child(primary_button("Close", "settings-close", |s, _| s.close_settings(), k));
    open_dialog("settings", "Settings", State::close_settings)
        .child(body().shrink().min_h(0.0).children(sections))
        .child(actions)
        .build(k, layer);
}
