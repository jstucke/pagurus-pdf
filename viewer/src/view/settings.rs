//! The sections of the Settings dialog (see `crate::settings_dialog`), each a heading and what's
//! under it; the dialog around them is `view::dialog`'s.
//!
//! "Signatures" lists the trusted certificates: a row says whom the certificate names, whether it
//! trusts an issuer or a signer, who issued it and when it expires; or for a file that isn't used,
//! its name and the reason. The list scrolls, and takes the room the dialog has. Under it are
//! "Import…", "Import from the system…" and "Remove", and what there is to say about the last of these,
//! such as why it failed. The system's certificates to import from are a list of the same kind, in
//! the dialog's place.

use std::time::SystemTime;

use pdfcore::{TrustedCertificate, TrustedKind};
use rune::tok::{radius, space};
use rune::{Color, El, ScrollSpec, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit};

use super::theme::theme;
use crate::save::file_name;
use crate::settings_dialog::{
    LIST, SYSTEM_LIST, SettingsDialog, SystemCertificate, SystemList, row_key, system_row_key,
};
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
    rows = rows.children(unreadable(&trusted.unreadable, k));
    let files = trusted.files.iter().enumerate();
    rows = rows.children(files.map(|(i, file)| trusted_row(file, i, dialog.selected() == Some(i), now, k)));
    let list = certificates_list(LIST, "Trusted certificates", rows, dialog.selected().map(row_key), k)
        .on_key(|s: &mut State, e, tx| s.trusted_key(e, tx));
    let import = Button::new("Import…")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(State::ask_certificate_file)
        .build(k)
        .key("trusted-import")
        .label("Import a certificate…")
        .press_on_return();
    let import_system = Button::new("Import from the system…")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(State::show_system_certificates)
        .build(k)
        .key("trusted-import-system")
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
        .child(row().w_full().gap(space::S2).child(import).child(import_system).child(remove));
    // Cut where a long file name would leave the list no room.
    let note = dialog.note().map(|note| {
        let color = if note.failed { k.c.danger.fg } else { k.c.text_base };
        line("settings-note", note.text.clone()).max_lines(3).color(color).help(note.text.clone())
    });
    content.children(note)
}

/// A line for each folder or file that can't be read, as `whys` say.
fn unreadable(whys: &[String], k: &Kit) -> impl Iterator<Item = El> {
    let (font, color) = (k.ty.body, k.c.danger.fg);
    whys.iter().map(move |why| {
        let why = format!("Couldn't read {}", one_line(why));
        text(why).font(font).color(color).wrap_anywhere().w_full().px(space::S2)
    })
}

/// The list keyed `key` with `rows` of certificates, the one keyed `active` being chosen.
fn certificates_list(key: &'static str, label: &'static str, rows: El, active: Option<String>, k: &Kit) -> El {
    // Focus stays on the list; the selected row is what a screen reader follows.
    let list = col()
        .key(key)
        .role("listbox")
        .label(label)
        .focusable(true)
        .w_full()
        .shrink()
        .min_h(LIST_MIN_H)
        .max_h(LIST_H)
        .radius(radius::MD)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_muted)
        .child(
            col()
                .key(format!("{key}-scroll"))
                .w_full()
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .padding(space::S1)
                .child(rows),
        );
    match active {
        Some(row) => list.active_descendant(row),
        None => list,
    }
}

/// The system's certificates `list`, to import one, as it is at `now`.
pub(super) fn system_certificates(list: &SystemList, now: SystemTime, k: &Kit) -> El {
    let line = |key: &'static str, what: &'static str| {
        text(what).key(key).font(k.ty.body).color(k.c.text_muted).wrap_anywhere().w_full()
    };
    let mut rows = col().w_full();
    if list.certificates().is_empty() && list.unreadable().is_empty() {
        rows = rows.child(line("system-none", "No certificates were added to this computer").px(space::S2));
    }
    rows = rows.children(unreadable(list.unreadable(), k));
    rows =
        rows.children(list.certificates().iter().enumerate().map(|(i, SystemCertificate { certificate, trusted })| {
            let about = about(certificate, trusted.then_some("Already trusted"), now);
            let selected = list.selected() == Some(i);
            certificate_row(system_row_key(i), certificate.name(), (about, k.c.text_muted), selected, k)
                .on_press_tx(move |s: &mut State, tx| s.choose_system_certificate(i, tx))
        }));
    let intro = "Issuers' certificates added to this computer, without those that came with the system. They're there \
                 for secure connections: import only one whose issuer you trust to say who signed.";
    let import = Button::new("Import…")
        .variant(ButtonVariant::Neutral)
        .disabled(list.to_import().is_none())
        .on_press(State::import_system_certificate)
        .build(k)
        .key("system-import")
        .label("Import the chosen certificate…")
        .press_on_return();
    let mut all = certificates_list(
        SYSTEM_LIST,
        "Certificates added to this computer",
        rows,
        list.selected().map(system_row_key),
        k,
    )
    .on_key(|s: &mut State, e, tx| s.system_certificates_key(e, tx));
    if list.selected().is_some() {
        all = all.autofocus();
    }
    // Away from where the question it leads to has its buttons.
    let actions = row().w_full().child(import);
    col().w_full().shrink().min_h(0.0).gap(space::S2).child(line("system-intro", intro)).child(all).child(actions)
}

/// What a row says about `certificate`: what it's trusted as, if it is, who issued it, and when it
/// expires, seen from `now`.
fn about(certificate: &TrustedCertificate, trust: Option<&str>, now: SystemTime) -> String {
    let expiry = certificate.details().valid_to;
    let expires = if expiry < now { "expired" } else { "expires" };
    let issued = trust.map_or("Issued".into(), |trust| format!("{trust} · issued"));
    format!("{issued} by {} · {expires} {}", certificate.issuer_name(), utc_date(expiry))
}

/// The row of trusted certificate `file`, at `i` in the list; `selected`, it's filled.
fn trusted_row(file: &TrustedFile, i: usize, selected: bool, now: SystemTime, k: &Kit) -> El {
    let name = one_line(&file_name(&file.path));
    let (title, about, color) = match &file.certificate {
        Ok(certificate) => {
            let kind = match certificate.kind() {
                TrustedKind::Issuer => "Trusted as an issuer",
                TrustedKind::Signer => "Trusted as a signer",
            };
            (certificate.name(), about(certificate, Some(kind), now), k.c.text_muted)
        }
        Err(why) => (name, format!("Not used: {why}"), k.c.danger.fg),
    };
    certificate_row(row_key(i), title, (about, color), selected, k)
        .help(file.path.display().to_string())
        .on_press_tx(move |s: &mut State, tx| s.choose_trusted(i, tx))
}

/// The row keyed `key` of a list of certificates: `title`, and under it what there is to say
/// `about` it, in its color; `selected`, it's filled.
fn certificate_row(key: String, title: String, (about, color): (String, Color), selected: bool, k: &Kit) -> El {
    let mut fill = col().w_full().px(space::S2).py(space::S1).radius(radius::MD).hover(k.c.hover);
    if selected {
        fill = fill.fill(theme(k.dark).selected);
    }
    let title_line =
        text(title.clone()).key(format!("{key}-name")).font(k.ty.body_medium).color(k.c.text_base).truncate().w_full();
    let about_line =
        text(about.clone()).key(format!("{key}-about")).font(k.ty.text_xsmall).color(color).wrap_anywhere();
    col()
        .key(key)
        .role("option")
        .focus_selected(selected)
        .label(title)
        .description(about)
        .w_full()
        .child(fill.child(title_line).child(about_line.w_full()).a11y_hidden())
}
