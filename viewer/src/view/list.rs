//! What the lists that take the keys share: the frame around their rows ([`list`], [`viewport`])
//! and a row with its hover and selected fill ([`list_row`], [`row_fill`]). Each view builds what
//! its rows show, and adds what a press on one does and any gap between them.
//!
//! The outline has a frame of its own, as a tree whose view is all in one file (ADR 0001), and so
//! have the settings' lists, in a box in their dialog.

use rune::tok::{radius, space};
use rune::{El, KeyEvent, ScrollSpec, Tx, col};
use rune_kit::Kit;

use super::theme::theme;
use crate::state::State;

/// The list keyed `key`, named `label` to assistive technology, around its `viewport`; `on_key`
/// is what its keys do. Focus stays on the list; the row keyed `active` is what a screen reader
/// follows.
pub(super) fn list(
    key: &'static str,
    label: &'static str,
    active: Option<String>,
    on_key: fn(&mut State, &KeyEvent, &mut Tx) -> bool,
    viewport: El,
) -> El {
    let list = col()
        .key(key)
        .role("listbox")
        .label(label)
        .focusable(true)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_key(move |s: &mut State, e, tx| s.list_key(e, tx, on_key))
        .child(viewport);
    match active {
        Some(row) => list.active_descendant(row),
        None => list,
    }
}

/// The part of a list that scrolls, keyed `key`, around its `rows`.
pub(super) fn viewport(key: &'static str, rows: El) -> El {
    col().key(key).w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(rows)
}

/// `rows`, a list built as it scrolls (`El::virtual_rows`), with two views of rows built above and
/// below the one showing, more than Rune does by itself: a screen reader finds only built rows.
/// More are built once fewer than 1.75 views are left on a side.
pub(super) fn built_ahead(rows: El) -> El {
    rows.virtual_overscan(2.0, 1.75)
}

/// The row keyed `key` around `parts`, filled if it's `selected`. Assistive technology hears the
/// name and description the view gives it, so parts that only repeat them are to be hidden.
pub(super) fn list_row(key: String, selected: bool, k: &Kit, parts: impl IntoIterator<Item = El>) -> El {
    let fill = row_fill(col().w_full().px(space::S2).py(space::S1), selected, k);
    col().key(key).role("option").focus_selected(selected).w_full().child(fill.children(parts))
}

/// `e` with a row's rounded corners and hover, filled if it's `selected`: for a row that is
/// itself filled, as a file's or a page's.
pub(super) fn row_fill(e: El, selected: bool, k: &Kit) -> El {
    let e = e.radius(radius::MD).hover(k.c.hover);
    if selected { e.fill(theme(k.dark).selected) } else { e }
}
