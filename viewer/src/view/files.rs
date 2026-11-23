//! The sidebar's Files tab: the heading "Attached files", then the open document's attached
//! files (see `crate::attached_files`), or a line saying it has none and Add file….
//!
//! A row shows the file's name and size on its first line, its description on a second, each
//! cut with "…" when too long; its tooltip gives the whole name and the date it was last changed.
//! Assistive technology reads the name and size as its name, the description after it.

use pdfcore::AttachedFile;
use rune::tok::{radius, space};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{Button, Kit};

use super::SELECTED;
use crate::attached_files::{LIST, SCROLL, row_key};
use crate::state::State;

/// The Files tab.
pub(super) fn files_tab(s: &State, k: &Kit) -> El {
    let heading = row()
        .key("files-heading")
        .w_full()
        .px(space::S1)
        .child(text("Attached files").role("heading").level(2).font(k.ty.body_medium).color(k.c.text_strong));
    let tab = col().key("files-tab").w_full().grow(1.0).min_h(0.0).gap(space::S1).child(heading);
    let files = s.attached_files.files();
    if files.is_empty() {
        return tab.child(empty(k));
    }
    let rows = files.iter().enumerate().map(|(i, f)| file_row(f, i, s.attached_files.selected() == Some(i), k));
    let viewport = col()
        .key(SCROLL)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(col().w_full().children(rows));
    // Focus stays on the list; the selected row is what a screen reader follows.
    let mut list =
        col().key(LIST).role("listbox").label("Attached files").focusable(true).w_full().grow(1.0).min_h(0.0);
    if let Some(i) = s.attached_files.selected() {
        list = list.active_descendant(row_key(i));
    }
    tab.child(list.on_key(|s: &mut State, e, tx| s.files_key(e, tx)).child(viewport))
}

/// The row of file `f`, at `i` in the list.
fn file_row(f: &AttachedFile, i: usize, selected: bool, k: &Kit) -> El {
    let key = row_key(i);
    let label = match f.size {
        Some(size) => format!("{}, {size}", f.name),
        None => f.name.clone(),
    };
    let mut first = row()
        .key(format!("{key}-name"))
        .w_full()
        .gap(space::S2)
        .child(text(f.name.clone()).font(k.ty.body).color(k.c.text_base).truncate().grow(1.0).min_w(0.0));
    if let Some(size) = f.size {
        first = first.child(text(size.to_string()).font(k.ty.body).color(k.c.text_muted));
    }
    let mut look = col().w_full().child(first);
    if let Some(description) = &f.description {
        look = look.child(
            text(description.clone())
                .key(format!("{key}-description"))
                .font(k.ty.body)
                .color(k.c.text_muted)
                .truncate()
                .w_full(),
        );
    }
    let mut e = col()
        .key(key)
        .role("option")
        .label(label)
        // Not the tooltip, which a description would otherwise default to.
        .description(f.description.clone().unwrap_or_default())
        .focus_selected(selected)
        .help(f.name.clone())
        .w_full()
        .px(space::S2)
        .py(space::S1)
        .radius(radius::MD)
        .hover(k.c.hover)
        .on_press_tx(move |s: &mut State, tx| s.press_file(i, tx))
        .child(look.a11y_hidden());
    if let Some(date) = f.modified {
        e = e.help_row(format!("Modified {date}"));
    }
    if selected {
        e = e.fill(SELECTED);
    }
    e
}

/// What the tab shows for a document without attached files: a line saying so, and Add file…,
/// disabled until files can be added.
fn empty(k: &Kit) -> El {
    col()
        .key("files-empty")
        .w_full()
        .padding(space::S2)
        .gap(space::S2)
        .items_center()
        .child(text("No attached files").font(k.ty.body).color(k.c.text_muted))
        .child(Button::new("Add file…").disabled(true).build(k).key("add-file"))
}
