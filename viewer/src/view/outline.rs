//! The sidebar and the outline's tree in it: the tree's view is all here, so it can be swapped
//! (see docs/adr/0001); its model and keys are in `crate::outline`.
//!
//! The rows are rune-kit's (`TreeItem`: indent, disclosure triangle, a one-line title ending in
//! "…" with the whole title as its tooltip), over its `TreeModel`, which keeps the open entries,
//! the cursor and the keys. The tree around them is our own, after rune-kit's `Tree`, because
//! there a click anywhere on an entry with entries under it also opens or closes it: here only
//! the triangle does, and a click on the title jumps. Entries that lead nowhere are dimmed.

use std::borrow::Cow;
use std::rc::Rc;

use rune::tok::{self, space};
use rune::{El, GrowthSpec, ScrollSpec, col, el};
use rune_kit::{Kit, TreeItem, TreeStyle};

use crate::outline::{SIDEBAR_W, TREE};
use crate::state::State;

/// The sidebar, with the outline.
pub(super) fn sidebar(s: &State, k: &Kit, t: &tok::Theme) -> El {
    col()
        // Not "sidebar": that's the toolbar button's.
        .key("sidebar-pane")
        .w(SIDEBAR_W)
        .h_full()
        .padding(space::S1)
        .fill(t.card)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.separator)
        .child(tree(s, k))
}

fn tree(s: &State, k: &Kit) -> El {
    let style = TreeStyle::from_kit(k);
    let kit = Rc::new(k.clone());
    let dimmed = k.c.text_muted;
    let row = move |s: &State, i: usize| -> El {
        let Some((item, r)) = s.outline.row(i) else { return el() };
        let mut look = TreeItem::new(item.title.clone());
        if item.action.is_none() {
            look = look.label_color(dimmed);
        }
        let id = r.id.to_owned();
        let mut e = look.build(&kit, &r, &style).key(r.id);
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
                    .on_press(move |s: &mut State| s.outline.toggle(&toggled)),
            );
        }
        e.on_press_tx(move |s: &mut State, tx| s.click_outline_entry(&id, tx))
    };
    let rows = col()
        .key("outline-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(s.outline.visible_len(), style.row_height, |s: &State, i| Cow::Borrowed(s.outline.visible_id(i).unwrap_or_default()), row);
    let viewport = col()
        // Not "viewport": that's the document's.
        .key("outline-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        // PageUp and PageDown move by a screen of rows, less one.
        .on_layout(move |s: &mut State, r| s.outline_page_rows = ((r[3] / style.row_height).floor() as usize).saturating_sub(1).max(1))
        .child(rows);
    let mut root = col().key(TREE).role("tree").label("Outline").focusable(true).w_full().grow(1.0).min_h(0.0);
    // Focus stays on the tree; the row under the cursor is what a screen reader follows.
    if let Some(id) = s.outline.cursor() {
        root = root.active_descendant(id);
    }
    root.on_key(|s: &mut State, e, tx| s.outline_key(e, tx)).child(viewport)
}
