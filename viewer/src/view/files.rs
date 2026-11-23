//! The sidebar's Files tab: the heading "Attached files", then the action strip and the open
//! document's attached files (see `crate::attached_files`) with a context menu on each, or a line
//! saying it has none and Add file….
//!
//! A row shows the file's name and size on its first line, its description on a second, each
//! cut with "…" when too long; its tooltip gives the whole name and the date it was last changed.
//! Assistive technology reads the name and size as its name, the description after it.

use pdfcore::AttachedFile;
use rune::tok::{self, radius, space};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{Button, Kit, MenuItem, context_menu};

use super::SELECTED;
use super::icons::{FILE_ARROW_DOWN, FILE_PLUS, TRASH};
use super::toolbar::{action_icon_button, with_reason};
use crate::attached_files::{LIST, SCROLL, row_key};
use crate::state::State;

/// How wide a file's context menu is on a document whose files can't change, so the reason
/// under Remove shows whole.
const BLOCKED_MENU_W: f32 = 420.0;

/// The Files tab. The open context menu goes in `layer`.
pub(super) fn files_tab(s: &State, k: &Kit, t: &tok::Theme, layer: &mut Vec<El>) -> El {
    let heading = row()
        .key("files-heading")
        .w_full()
        .px(space::S1)
        .child(text("Attached files").role("heading").level(2).font(k.ty.body_medium).color(k.c.text_strong));
    // Files of any type dropped from another app anywhere on the tab are attached, PDFs too
    // (rather than opened); a read-only document takes none, saying why.
    let tab = col()
        .key("files-tab")
        .on_drop_files(|s: &mut State, files, tx| s.add_files(files, tx))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(space::S1)
        .child(heading);
    let files = s.attached_files.files();
    if files.is_empty() {
        return tab.child(empty(s, k));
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
    let list = list.on_key(|s: &mut State, e, tx| s.files_key(e, tx)).child(viewport);
    tab.child(action_strip(s, t)).child(file_menu(s, list, k, layer))
}

/// The buttons for the file actions: Add file…, and those that act on the selected file (Save a
/// copy…, Remove). One that can't act is disabled, its tooltip saying why.
fn action_strip(s: &State, t: &tok::Theme) -> El {
    let add_blocked = s.files_blocked();
    let add =
        action_icon_button(&FILE_PLUS, "Add file…", "add-file", add_blocked.is_none(), t, |s, tx| s.ask_add_file(tx));
    let blocked = s.attached_files.save_copy_blocked();
    let save =
        action_icon_button(&FILE_ARROW_DOWN, "Save a copy…", "save-file-copy", blocked.is_none(), t, |s, tx| {
            s.save_file_copy(tx)
        });
    let remove_blocked = s.remove_file_blocked();
    let remove = action_icon_button(&TRASH, "Remove", "remove-file", remove_blocked.is_none(), t, |s, tx| {
        s.remove_selected_file(tx)
    });
    row()
        .key("file-actions")
        .role("toolbar")
        .label("File actions")
        .w_full()
        .gap(space::S1)
        .child(with_reason(add, add_blocked))
        .child(with_reason(save, blocked))
        .child(with_reason(remove, remove_blocked))
}

/// The context menu of the row it's open on (the selected one), around `list`: Save a copy…
/// and Remove, which is disabled, saying why, on a document whose files can't change.
fn file_menu(s: &State, list: El, k: &Kit, layer: &mut Vec<El>) -> El {
    let mut remove = MenuItem::new("Remove").icon(&TRASH).on_select_tx(|s: &mut State, tx| s.remove_selected_file(tx));
    let mut menu = context_menu("filemenu", list, s.attached_files.menu);
    if let Some(why) = s.files_blocked() {
        remove = remove.disabled(true).description(why);
        // Wide enough for the reason to show whole.
        menu = menu.min_width(BLOCKED_MENU_W);
    }
    menu.item(
        MenuItem::new("Save a copy…").icon(&FILE_ARROW_DOWN).on_select_tx(|s: &mut State, tx| s.save_file_copy(tx)),
    )
    .item(remove)
    .on_close(|s: &mut State| s.attached_files.menu = None)
    .build(k, layer)
    .w_full()
    .grow(1.0)
    .min_h(0.0)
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
        .on_secondary_press(move |s: &mut State, at, tx| s.open_file_menu(i, at, tx))
        .child(look.a11y_hidden());
    if let Some(date) = f.modified {
        e = e.help_row(format!("Modified {date}"));
    }
    if selected {
        e = e.fill(SELECTED);
    }
    e
}

/// What the tab shows for a document without attached files: a line saying so, and Add file…
/// (disabled, saying why, if its files can't change).
fn empty(s: &State, k: &Kit) -> El {
    let blocked = s.files_blocked();
    let mut add =
        Button::new("Add file…").disabled(blocked.is_some()).on_press_tx(|s: &mut State, tx| s.ask_add_file(tx));
    // The kit's button gives assistive technology its own help, not the element's.
    if let Some(why) = blocked {
        add = add.help(why);
    }
    col()
        .key("files-empty")
        .w_full()
        .padding(space::S2)
        .gap(space::S2)
        .items_center()
        .child(text("No attached files").font(k.ty.body).color(k.c.text_muted))
        .child(add.build(k).key("add-file"))
}
