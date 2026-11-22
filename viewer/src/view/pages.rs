//! The sidebar's Pages tab: the action strip, then the pages' thumbnails (see the glossary) in
//! their grid, with a context menu on each; its sizes are in `crate::pages`.
//!
//! The grid builds only the rows near its scroll position (Rune's virtual rows), so a long
//! document costs no more than a short one.

use std::borrow::Cow;

use rune::tok::{self, radius, space, type_};
use rune::{Color, Cursor, Drag, El, GrowthSpec, ScrollPos, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, MenuItem, context_menu};

use super::icons::{FILE_PLUS, ROTATE_LEFT, ROTATE_RIGHT, TRASH};
use super::toolbar::action_icon_button;
use crate::edit::Rotation;
use crate::insert::slot_after;

use crate::pages::{
    CELL_GAP, CELL_H, CELL_PAD, CELL_W, LIST, NUMBER_GAP, NUMBER_H, ROW_H, SCROLL, THUMB, ThumbsInView, columns,
    grid_width, row_key, thumb_size,
};
use crate::state::State;

/// The Pages tab in `width` points of the sidebar: the action strip and the thumbnails. The
/// open context menu goes in `layer`.
pub(super) fn pages_tab(s: &State, width: f32, k: &Kit, t: &tok::Theme, layer: &mut Vec<El>) -> El {
    // PDFs dropped from another app anywhere on the tab go in where they're dropped (above
    // the thumbnails, before the first); a read-only document takes none, saying why, rather
    // than letting the drop open them.
    col()
        .key("pages-tab")
        .accepts_extensions(&["pdf"])
        .on_drop_files(|s: &mut State, files, tx| s.drop_pdfs_on_thumbnails(files, tx))
        .on_drop_move(|s: &mut State, p, _| s.file_drop_move(p.window_x, p.window_y))
        .on_drop_hover(|s: &mut State, over, _| {
            if !over {
                s.file_drop = None;
            }
        })
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(space::S1)
        .child(action_strip(s, t))
        .child(thumbnails(s, width, k, layer))
}

/// The buttons for the page actions, which act on the selected pages (see `crate::edit`), and
/// Insert pages… (see `crate::insert`). On a read-only document they're disabled, their tooltip
/// saying why; so is Delete when every page is selected.
fn action_strip(s: &State, t: &tok::Theme) -> El {
    let rotate = |rotation| move |s: &mut State, tx: &mut rune::Tx| s.rotate_pages(s.pages_to_act_on(), rotation, tx);
    let delete = |s: &mut State, tx: &mut rune::Tx| s.delete_pages(s.pages_to_act_on(), tx);
    let with_reason = |b: El, blocked: Option<&'static str>| match blocked {
        Some(why) => b.help(why),
        None => b,
    };
    let blocked = s.page_edits_blocked();
    let button = |icon_, name, key, press| {
        with_reason(action_icon_button(icon_, name, key, blocked.is_none(), t, press), blocked)
    };
    let delete_blocked = s.delete_blocked(&s.pages_to_act_on());
    let delete_button = with_reason(
        action_icon_button(&TRASH, "Delete", "delete-pages", delete_blocked.is_none(), t, delete),
        delete_blocked,
    );
    let insert = |s: &mut State, tx: &mut rune::Tx| s.ask_insert_pages(s.insert_slot(), tx);
    let insert_button = with_reason(
        action_icon_button(&FILE_PLUS, "Insert pages…", "insert-pages", blocked.is_none(), t, insert),
        blocked,
    );
    row()
        .key("page-actions")
        .role("toolbar")
        .label("Page actions")
        .w_full()
        .gap(space::S1)
        .child(button(&ROTATE_LEFT, "Rotate left", "rotate-left", rotate(Rotation::Left)))
        .child(button(&ROTATE_RIGHT, "Rotate right", "rotate-right", rotate(Rotation::Right)))
        .child(delete_button)
        .child(insert_button)
}

/// How wide the thumbnails' context menu is on a read-only document, so the reason under each
/// item shows whole.
const BLOCKED_MENU_W: f32 = 330.0;

/// The context menu of the thumbnail it's open on, around `list`, with the page actions for
/// the pages it acts on (see `crate::pages`) and inserting pages before or after them. On a
/// read-only document they're disabled, a line under each saying why (a menu item has no
/// tooltip).
fn thumb_menu(s: &State, list: El, k: &Kit, layer: &mut Vec<El>) -> El {
    let rotate = |rotation| {
        move |s: &mut State, tx: &mut rune::Tx| {
            let pages = s.thumb_menu_pages();
            s.thumb_menu = None;
            s.rotate_pages(pages, rotation, tx);
        }
    };
    let delete = |s: &mut State, tx: &mut rune::Tx| {
        let pages = s.thumb_menu_pages();
        s.thumb_menu = None;
        s.delete_pages(pages, tx);
    };
    let blocked = s.page_edits_blocked();
    let with_reason = |item: MenuItem, blocked: Option<&'static str>| match blocked {
        Some(why) => item.disabled(true).description(why),
        None => item,
    };
    let item = |label, icon_, press| with_reason(MenuItem::new(label).icon(icon_).on_select_tx(press), blocked);
    // Every page selected leaves Delete disabled, saying why, when nothing else is.
    let delete_blocked = s.delete_blocked(&s.thumb_menu_pages());
    let delete_item = with_reason(MenuItem::new("Delete").icon(&TRASH).on_select_tx(delete), delete_blocked);
    // Before the first page the menu acts on, or after the last.
    let insert = |after: bool| {
        move |s: &mut State, tx: &mut rune::Tx| {
            let pages = s.thumb_menu_pages();
            s.thumb_menu = None;
            let at = if after { slot_after(&pages) } else { pages.into_iter().min().unwrap_or(0) };
            s.ask_insert_pages(at, tx);
        }
    };
    let insert_item =
        |label, after| with_reason(MenuItem::new(label).icon(&FILE_PLUS).on_select_tx(insert(after)), blocked);
    let menu = context_menu("thumbmenu", list, s.thumb_menu.map(|m| m.at));
    // Wide enough for the reason to show whole.
    let menu = if blocked.or(delete_blocked).is_some() { menu.min_width(BLOCKED_MENU_W) } else { menu };
    menu.item(item("Rotate left", &ROTATE_LEFT, rotate(Rotation::Left)))
        .item(item("Rotate right", &ROTATE_RIGHT, rotate(Rotation::Right)))
        .item(delete_item)
        .item(insert_item("Insert pages before…", false))
        .item(insert_item("Insert pages after…", true))
        .on_close(|s: &mut State| s.thumb_menu = None)
        .build(k, layer)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
}

/// Thickness of the drag-reorder insertion indicator, in points.
const INDICATOR: f32 = 3.0;

/// The thumbnails, in `width` points of the sidebar, with the context menu open on one in
/// `layer`.
fn thumbnails(s: &State, width: f32, k: &Kit, layer: &mut Vec<El>) -> El {
    let cols = columns(width);
    let n = s.page_count();
    let rows_n = n.div_ceil(cols);
    let kit = k.clone();
    // The grid is centred; a short last row starts at its left edge, under the others.
    let grid_w = grid_width(cols);
    let build = move |s: &State, r: usize| -> El {
        let drag = s.thumb_drag();
        // Where a thumbnail drag, or a drag of PDFs from another app, would drop.
        let target = drag.and_then(|(_, t)| t).or(s.file_drop);
        let mut cells = row().w(grid_w).gap(CELL_GAP);
        for i in r * cols..((r + 1) * cols).min(s.page_count()) {
            let dimmed = drag.is_some_and(|(moving, _)| moving.contains(&i));
            cells = cells.child(thumbnail(s, i, dimmed, &kit));
        }
        // Always drawn on `target.row` (the hovered row) so virtual rows never clip or unmount it:
        // in one column, at the row's top edge when `slot == row` and in its bottom gap otherwise;
        // in several columns, vertically at column edge `target.col`.
        if let Some(target) = target
            && target.row == r
        {
            let bar = |x: f32, y: f32, w: f32, h: f32| {
                el().key("thumb-drop-indicator")
                    .a11y_hidden()
                    .absolute(x, y)
                    .size(w, h)
                    .fill(kit.c.border_focus)
                    .radius(INDICATOR / 2.0)
            };
            if cols == 1 {
                let y = if target.slot == r { 0.0 } else { CELL_H + (CELL_GAP - INDICATOR) / 2.0 };
                cells = cells.child(bar(0.0, y, CELL_W, INDICATOR));
            } else {
                let x = if target.col == 0 {
                    0.0
                } else if target.col == cols {
                    grid_w - INDICATOR
                } else {
                    target.col as f32 * (CELL_W + CELL_GAP) - (CELL_GAP + INDICATOR) / 2.0
                };
                cells = cells.child(bar(x, 0.0, INDICATOR, CELL_H));
            }
        }
        row().key(row_key(cols, r)).w_full().h(ROW_H).pb(CELL_GAP).justify_center().child(cells)
    };
    let rows = col()
        .key("thumbnail-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(rows_n, ROW_H, move |_: &State, r| Cow::Owned(row_key(cols, r)), build)
        // Which thumbnails to render (see `crate::schedule`).
        .on_visible_rows(move |s: &mut State, rows| {
            let view = ThumbsInView { rows, cols };
            let changed = s.thumbs_in_view != view;
            s.thumbs_in_view = view;
            changed
        });
    let thumb_scroll = s.thumb_scroll.clone();
    let mut viewport = col()
        .key(SCROLL)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .on_layout_tx(|s: &mut State, r, tx| {
            s.thumb_viewport = r;
            tx.live_only();
        })
        .on_scroll_offset(move |p: ScrollPos| thumb_scroll.set(p.offset))
        .child(rows);
    if s.thumb_drag().is_some() {
        viewport = viewport.cursor(Cursor::Grabbing);
    }
    // Focus stays on the list; the thumbnail the arrows move from is what a screen reader follows.
    let list = col()
        .key(LIST)
        .role("listbox")
        .label("Pages")
        .focusable(true)
        .active_descendant(format!("thumb{}", s.selected_pages.cursor()))
        .on_key(|s: &mut State, e, tx| s.pages_key(e, tx))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(viewport);
    thumb_menu(s, list, k, layer)
}

/// Under a selected thumbnail: the colour of the text selection's highlight, fainter.
const SELECTED: Color = Color { r: 0.22, g: 0.47, b: 1.0, a: 0.22 };

/// Page `i`'s thumbnail: its image, centred in the box, and its number below, in a badge on the
/// page the reader is on. A selected one is highlighted, its image outlined.
fn thumbnail(s: &State, i: usize, dimmed: bool, k: &Kit) -> El {
    let Some(doc) = &s.doc else { return el() };
    let page = &doc.pages[i];
    let selected = s.selected_pages.contains(i);
    let [w, h] = thumb_size(page.size);
    let mut image = el()
        .key(format!("thumbimage{i}"))
        .size(w, h)
        .fill(Color::WHITE)
        .shadow(1.0, 4.0, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.28 })
        .pixels(&page.thumb);
    if selected {
        image = image.outline(2.0, 1.0, k.c.border_focus);
    }
    let number = text(format!("{}", i + 1)).font(type_::BODY).h(NUMBER_H).a11y_hidden();
    let number = if i == s.page {
        el().key("current").px(space::S2).radius(radius::SM).fill(k.c.border_focus).child(number.color(Color::WHITE))
    } else {
        number.color(k.c.text_muted)
    };
    let mut cell = col()
        .key(format!("thumb{i}"))
        .role("option")
        .label(format!("Page {} of {}", i + 1, doc.pages.len()))
        .focus_selected(selected)
        .on_press_tx(move |s: &mut State, tx| s.on_thumb_press(i, tx))
        .on_secondary_press(move |s: &mut State, at, _| s.open_thumb_menu(i, at))
        .w(CELL_W)
        .h(CELL_H)
        .pt(CELL_PAD)
        .gap(NUMBER_GAP)
        .items_center()
        .hover(k.c.hover)
        .radius(radius::MD)
        .child(col().size(THUMB, THUMB).center().child(image))
        .child(number);
    if s.page_edits_blocked().is_none() {
        cell = cell.on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| s.on_thumb_drag(i, d, tx));
    }
    if selected {
        cell = cell.fill(SELECTED);
    }
    if dimmed {
        cell = cell.opacity(0.45);
    }
    cell
}
