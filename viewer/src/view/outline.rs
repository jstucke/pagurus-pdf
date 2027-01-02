//! The outline's tree in the sidebar: its view is all here, so it can be swapped (see
//! docs/adr/0001); its model and keys are in `crate::outline`.
//!
//! The rows are rune-kit's (`TreeItem`: indent, disclosure triangle, a one-line title ending in
//! "…" with the whole title as its tooltip), over its `TreeModel`, which keeps the open entries,
//! the cursor and the keys. The tree around them is our own, after rune-kit's `Tree`, because
//! there a click anywhere on an entry with entries under it also opens or closes it: here only
//! the triangle does, and a click on the title does what the entry does (jumps, or asks about a
//! web address). Entries that lead nowhere are dimmed; an entry that leads to a web address has
//! the address in its tooltip.

use std::borrow::Cow;
use std::rc::Rc;

use pdfcore::Action;
use rune::{Drag, El, GrowthSpec, ScrollSpec, Tx, col, el};
use rune_kit::{Kit, TreeItem, TreeStyle};

use super::OPEN_AT_ONCE;
use super::list::built_ahead;
use crate::outline::TREE;
use crate::state::State;

/// The outline's tree.
pub(super) fn tree(s: &State, k: &Kit) -> El {
    let style = TreeStyle::from_kit(k);
    let kit = Rc::new(k.clone());
    let dimmed = k.c.text_muted;
    let row = move |s: &State, i: usize| -> El {
        let Some((item, r)) = s.per_doc.outline.row(i) else { return el() };
        let mut look = TreeItem::new(item.title.clone());
        if item.action.is_none() {
            look = look.label_color(dimmed);
        }
        let id = r.id.to_owned();
        let mut e = look.build(&kit, &r, &style).key(r.id);
        if let Some(Action::Open(address)) = &item.action {
            // The tooltip shows the address, as a web link's does, after the title, which the
            // kit's tooltip shows only while it's cut off: this layer over the row takes the
            // pointer's rest from the title (presses go on to the row).
            e = e.child(
                el().key("webhelp")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .a11y_hidden()
                    .help(item.title.clone())
                    .help_row(address.as_str().to_string())
                    .help_row(OPEN_AT_ONCE),
            );
        }
        if r.expanded.is_some() {
            // Over the triangle (the kit draws it in a 16-point lane after the indent): opens or
            // closes the entry, without choosing it.
            let x = style.padding + r.depth as f32 * style.indent;
            let toggled = id.clone();
            e = e.child(
                el().key("toggle")
                    .pin(Some(x), Some(0.0), None, Some(0.0))
                    .w(16.0)
                    .a11y_hidden()
                    .on_press(move |s: &mut State| s.per_doc.outline.toggle(&toggled)),
            );
        }
        // A pointer's press comes through both: the drag tells it from assistive technology's.
        let pressed = id.clone();
        e.on_drag(move |s: &mut State, d: &mut Drag, _| s.outline_row_drag(&pressed, d))
            .on_press(move |s: &mut State, tx: &mut Tx| s.press_outline_entry(&id, tx))
    };
    let rows = col().key("outline-rows").w_full().growth(GrowthSpec::default()).virtual_rows(
        s.per_doc.outline.visible_len(),
        style.row_height,
        |s: &State, i| Cow::Borrowed(s.per_doc.outline.visible_id(i).unwrap_or_default()),
        row,
    );
    let viewport = col()
        // Not "viewport": that's the document's.
        .key("outline-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        // PageUp and PageDown move by a screen of rows, less one.
        .on_layout(move |s: &mut State, r| {
            s.outline_page_rows = ((r[3] / style.row_height).floor() as usize).saturating_sub(1).max(1)
        })
        .child(built_ahead(rows));
    let mut root = col().key(TREE).role("tree").label("Outline").focusable(true).w_full().grow(1.0).min_h(0.0);
    // Focus stays on the tree; the row under the cursor is what a screen reader follows.
    if let Some(id) = s.per_doc.outline.cursor() {
        root = root.active_descendant(id);
    }
    root.on_key(|s: &mut State, e, tx| s.list_key(e, tx, State::outline_key)).child(viewport)
}
