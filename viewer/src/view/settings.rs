//! The sections of the Settings dialog (see `crate::settings_dialog`), each a heading and what's
//! under it; the dialog around them is `view::dialog`'s.
//!
//! "Signatures" lists the trusted certificates: a row says whom the certificate names, whether it
//! trusts an issuer or a signer, who issued it and when it expires; or for a file that isn't used,
//! its name and the reason. The list scrolls, and takes the room the dialog has. Under it are
//! "Import…" and "Remove", and what there is to say about the last of these,
//! such as why it failed.

use std::time::SystemTime;

use pdfcore::TrustedKind;
use rune::tok::{radius, space};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit};

use super::SELECTED;
use crate::save::file_name;
use crate::settings_dialog::{LIST, SettingsDialog, row_key};
use crate::sign::one_line;
use crate::signature_list::utc_date;
use crate::state::State;
use crate::trusted::TrustedFile;

/// How tall the list of trusted certificates is at most, and at least, in points.
const LIST_H: f32 = 240.0;
const LIST_MIN_H: f32 = 48.0;

/// A section of the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    Signatures,
}

impl Section {
    /// All of them, in the dialog's order.
    pub(super) const ALL: [Section; 1] = [Section::Signatures];

    fn heading(self) -> &'static str {
        match self {
            Section::Signatures => "Signatures",
        }
    }
}

/// Section `which` of `dialog`, as it is at `now`, under its heading.
pub(super) fn section(which: Section, dialog: &SettingsDialog, now: SystemTime, k: &Kit) -> El {
    let heading = text(which.heading()).role("heading").level(2).font(k.ty.body_medium).color(k.c.text_strong).w_full();
    let content = match which {
        Section::Signatures => trusted_certificates(dialog, now, k),
    };
    col().w_full().shrink().min_h(0.0).gap(space::S1).child(heading).child(content)
}

/// The trusted certificates, and what can be done with them.
fn trusted_certificates(dialog: &SettingsDialog, now: SystemTime, k: &Kit) -> El {
    let line = |key: &'static str, what: String| text(what).key(key).font(k.ty.body).wrap_anywhere().w_full();
    let trusted = dialog.trusted();
    let mut rows = col().w_full();
    if trusted.files.is_empty() && trusted.unreadable.is_empty() {
        rows = rows.child(line("trusted-none", "No trusted certificates".into()).color(k.c.text_muted).px(space::S2));
    }
    for why in &trusted.unreadable {
        rows = rows.child(
            text(format!("Couldn't read {}", one_line(why)))
                .font(k.ty.body)
                .color(k.c.danger.fg)
                .wrap_anywhere()
                .w_full()
                .px(space::S2),
        );
    }
    let files = trusted.files.iter().enumerate();
    rows = rows.children(files.map(|(i, file)| trusted_row(file, i, dialog.selected() == Some(i), now, k)));
    // Focus stays on the list; the selected row is what a screen reader follows.
    let mut list = col()
        .key(LIST)
        .role("listbox")
        .label("Trusted certificates")
        .focusable(true)
        .w_full()
        .shrink()
        .min_h(LIST_MIN_H)
        .max_h(LIST_H)
        .radius(radius::MD)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_muted)
        .on_key(|s: &mut State, e, tx| s.trusted_key(e, tx))
        .child(
            col()
                .key("trusted-scroll")
                .w_full()
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .padding(space::S1)
                .child(rows),
        );
    if let Some(i) = dialog.selected() {
        list = list.active_descendant(row_key(i));
    }
    let import = Button::new("Import…")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(State::ask_certificate_file)
        .build(k)
        .key("trusted-import")
        .label("Import a certificate…")
        .press_on_return();
    let remove = Button::new("Remove")
        .variant(ButtonVariant::Neutral)
        .disabled(!dialog.can_remove())
        .on_press_tx(State::remove_trusted)
        .build(k)
        .key("trusted-remove")
        .press_on_return();
    let intro = "Certificates you trust to say who signed:";
    let content = col()
        .w_full()
        .shrink()
        .min_h(0.0)
        .gap(space::S2)
        .child(line("trusted-intro", intro.into()).color(k.c.text_muted))
        .child(list)
        .child(row().w_full().gap(space::S2).child(import).child(remove));
    // Cut where a long file name would leave the list no room.
    let note = dialog.note().map(|note| {
        let color = if note.failed { k.c.danger.fg } else { k.c.text_base };
        line("settings-note", note.text.clone()).max_lines(3).color(color).help(note.text.clone())
    });
    content.children(note)
}

/// The row of trusted certificate `file`, at `i` in the list; `selected`, it's filled.
fn trusted_row(file: &TrustedFile, i: usize, selected: bool, now: SystemTime, k: &Kit) -> El {
    let key = row_key(i);
    let name = one_line(&file_name(&file.path));
    let (title, about, color) = match &file.certificate {
        Ok(certificate) => {
            let kind = match certificate.kind() {
                TrustedKind::Issuer => "Trusted as an issuer",
                TrustedKind::Signer => "Trusted as a signer",
            };
            let expiry = certificate.details().valid_to;
            let expires = if expiry < now { "expired" } else { "expires" };
            let about = format!("{kind} · issued by {} · {expires} {}", certificate.issuer_name(), utc_date(expiry));
            (certificate.name(), about, k.c.text_muted)
        }
        Err(why) => (name, format!("Not used: {why}"), k.c.danger.fg),
    };
    let mut fill = col().w_full().px(space::S2).py(space::S1).radius(radius::MD).hover(k.c.hover);
    if selected {
        fill = fill.fill(SELECTED);
    }
    let title_line =
        text(title.clone()).key(format!("{key}-name")).font(k.ty.body_medium).color(k.c.text_base).truncate().w_full();
    let about_line = text(about.clone()).key(format!("{key}-about")).font(k.ty.body).color(color).wrap_anywhere();
    col()
        .key(key)
        .role("option")
        .focus_selected(selected)
        .label(title)
        .description(about)
        .help(file.path.display().to_string())
        .w_full()
        .on_press_tx(move |s: &mut State, tx| s.choose_trusted(i, tx))
        .child(fill.child(title_line).child(about_line.w_full()).a11y_hidden())
}
