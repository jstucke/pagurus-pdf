//! Placing mode's hint bar (see `crate::placing`): what to do, under the toolbar and above the
//! signature bar. Assistive technology hears it as a status.

use rune::tok::{self, space};
use rune::{El, icon, row, text};
use rune_kit::Kit;

use super::icons::SIGNATURE;

/// The icon's size.
const ICON: f32 = 16.0;

/// The bar saying `hint`.
pub(super) fn placing_bar(hint: String, k: &Kit, t: &tok::Theme) -> El {
    row()
        .key("placing-bar")
        .w_full()
        .px(space::S3)
        .py(space::S2)
        .gap(space::S2)
        .center_y()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.separator)
        .child(icon(&SIGNATURE, ICON).color(t.text).a11y_hidden())
        .child(text(hint).key("placing-hint").role("status").font(k.ty.body).color(t.text).wrap().grow(1.0).min_w(0.0))
}
