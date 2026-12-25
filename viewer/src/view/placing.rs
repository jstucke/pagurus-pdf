//! Placing mode's hint bar (see `crate::placing`): what to do, under the toolbar and above the
//! signature bar. It has the info colors, as the window is in a mode while it shows. Assistive
//! technology hears it as a status.

use rune::tok::space;
use rune::{El, icon, row, text};
use rune_kit::Kit;

use super::icons::SIGNATURE;

/// The icon's size.
const ICON: f32 = 16.0;

/// The bar saying `hint`.
pub(super) fn placing_bar(hint: String, k: &Kit) -> El {
    row()
        .key("placing-bar")
        .w_full()
        .px(space::S3)
        .py(space::S2)
        .gap(space::S2)
        .center_y()
        .fill(k.c.info.bg)
        .border_sides([0.0, 0.0, 1.0, 0.0], k.c.info.border)
        .child(icon(&SIGNATURE, ICON).color(k.c.info.icon).a11y_hidden())
        .child(
            text(hint)
                .key("placing-hint")
                .role("status")
                .font(k.ty.body)
                .color(k.c.info.fg)
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        )
}
