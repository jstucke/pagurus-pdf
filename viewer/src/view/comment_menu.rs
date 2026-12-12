//! A comment's right-click menu (see `comments`): Edit comment, a text mark's colors, and
//! Delete as in its card; Open comment alone on a read-only document. It opens on the page, or
//! on the comment's row in the comment list (see `comment_list`).

use rune::{El, el};
use rune_kit::{Kit, MenuItem, context_menu};

use super::icons::TRASH;
use super::marks::swatch_color;
use crate::comments::{self, MenuFrom};
use crate::marks::Swatch;
use crate::state::State;

/// `area` with a comment's menu as its context menu, if it was opened `from` there (the document's
/// viewport, with the Mark menu, for the page; the comment list for its rows), open where the
/// right-click landed: Edit comment, a text mark's colors (its own checked), and Delete as in
/// the card; on a read-only document Open comment alone.
pub(super) fn comment_context_menu(s: &State, area: El, from: MenuFrom, k: &Kit, layer: &mut Vec<El>) -> El {
    let key = match from {
        MenuFrom::Page => "commentmenu",
        MenuFrom::List => "commentrowmenu",
    };
    // Open only on a comment there is.
    let menu = s.overlays.comment_menu.filter(|m| m.from == from && s.comment(m.id).is_some());
    let mut m = context_menu(key, area, menu.map(|m| m.at))
        .label("Comment")
        .on_close(|s: &mut State| s.overlays.comment_menu = None);
    if let Some(comment) = menu.and_then(|m| s.comment(m.id)) {
        let editable = s.comment_edits_blocked().is_none();
        let open = if editable { "Edit comment" } else { "Open comment" };
        m = m.item(MenuItem::new(open).key(format!("{key}-edit")).on_select_tx(State::open_menu_comment));
        if let Some(chosen) = menu.and_then(|m| s.mark_swatch_of(m.id)) {
            m = m.separator().group_label("Color");
            for swatch in Swatch::ALL {
                let dot = el().size(12.0, 12.0).radius(6.0).fill(swatch_color(swatch)).a11y_hidden();
                let item = MenuItem::new(swatch.name())
                    .key(format!("{key}-swatch-{}", swatch.name().to_lowercase()))
                    .lead(dot)
                    .checked(chosen == Some(swatch))
                    .on_select_tx(move |s: &mut State, tx| s.set_menu_comment_color(swatch, tx));
                m = m.item(item);
            }
        }
        if editable {
            let delete = MenuItem::new(comments::delete_label(comment))
                .key(format!("{key}-delete"))
                .icon(&TRASH)
                .on_select_tx(State::delete_menu_comment);
            m = m.separator().item(delete);
        }
    }
    // Sized as the area it wraps: the rest of the column.
    m.build(k, layer).w_full().grow(1.0).min_h(0.0)
}
