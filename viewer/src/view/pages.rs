//! The sidebar's Pages tab: the pages' thumbnails (see the glossary) in their grid; its sizes
//! are in `crate::pages`.
//!
//! The grid builds only the rows near its scroll position (Rune's virtual rows), so a long
//! document costs no more than a short one.

use std::borrow::Cow;

use rune::tok::{radius, space, type_};
use rune::{Color, El, GrowthSpec, ScrollSpec, col, el, row, text};
use rune_kit::Kit;

use crate::pages::{CELL_GAP, CELL_H, CELL_PAD, CELL_W, NUMBER_H, LIST, NUMBER_GAP, ROW_H, SCROLL, THUMB, ThumbsInView, columns, row_key, thumb_size};
use crate::state::State;

/// The thumbnails, in `width` points of the sidebar.
pub(super) fn thumbnails(s: &State, width: f32, k: &Kit) -> El {
    let cols = columns(width);
    let n = s.page_count();
    let rows_n = n.div_ceil(cols);
    let k = k.clone();
    // The grid is centred; a short last row starts at its left edge, under the others.
    let grid_w = cols as f32 * (CELL_W + CELL_GAP) - CELL_GAP;
    let build = move |s: &State, r: usize| -> El {
        let mut cells = row().w(grid_w).gap(CELL_GAP);
        for i in r * cols..((r + 1) * cols).min(s.page_count()) {
            cells = cells.child(thumbnail(s, i, &k));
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
    let viewport = col().key(SCROLL).w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(rows);
    // Focus stays on the list; the thumbnail the arrows move from is what a screen reader follows.
    col()
        .key(LIST)
        .role("listbox")
        .label("Pages")
        .focusable(true)
        .active_descendant(format!("thumb{}", s.selected_pages.cursor()))
        .on_key(|s: &mut State, e, tx| s.pages_key(e, tx))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(viewport)
}

/// Under a selected thumbnail: the colour of the text selection's highlight, fainter.
const SELECTED: Color = Color { r: 0.22, g: 0.47, b: 1.0, a: 0.22 };

/// Page `i`'s thumbnail: its image, centred in the box, and its number below, in a badge on the
/// page the reader is on. A selected one is highlighted, its image outlined.
fn thumbnail(s: &State, i: usize, k: &Kit) -> El {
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
        .on_press_tx(move |s: &mut State, tx| s.press_thumbnail(i, tx))
        .w(CELL_W)
        .h(CELL_H)
        .pt(CELL_PAD)
        .gap(NUMBER_GAP)
        .items_center()
        .hover(k.c.hover)
        .radius(radius::MD)
        .child(col().size(THUMB, THUMB).center().child(image))
        .child(number);
    if selected {
        cell = cell.fill(SELECTED);
    }
    cell
}
