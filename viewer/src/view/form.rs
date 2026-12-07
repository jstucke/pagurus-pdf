//! The form view (see `crate::form`): the form on a white sheet in the scrolling viewport, in
//! one column of the form's width, the first page area's header once at the top.
//!
//! The template's layouts map onto Rune's: `tb` is a column, `lr-tb` a wrapping row, a table
//! a column of rows whose cells take the column widths (`-1` sharing the rest), and a
//! positioned subform a box with its children at their `x`/`y`. Sizes are the template's,
//! times the zoom; what has no height grows with its content. Borders, fills and the form's
//! typefaces aren't drawn: fields are the view's own boxes, text is in the app's font at the
//! form's sizes.
//!
//! Fields that take input (see `crate::form`) are live: text inputs for text, dates, times and
//! numbers (a comb's over its cells), the kit's select for dropdowns, and checkboxes and radio
//! buttons that a press or Space toggles, and buttons with scripts. The others show their values
//! as text.
//!
//! A required field (or radio group) has a red line around its box; a flagged one a darker,
//! thicker line and a red box, and a tooltip saying what's wrong. The lines are outlines, and
//! the note counting the flags above the sheet has its line kept, so flags come and go without
//! moving anything.

use std::cell::RefCell;

use rune::tok::type_;
use rune::{
    Align as TextAlign, Color, El, Key, KeyEvent, ScrollPos, Shape, Span, SurfaceFit, TextEdit, TextStyle, Tx,
    WheelEvent, col, el, rich, row, text, text_input,
};
use rune_kit::{Kit, ScrollBar, ScrollBarStyle, Select, SelectAppearance};
use xfa::{Align, Content, Control, Font, Kind, Layout, Look, NodeId, Placement, Presence, Problem, RichText};

use crate::form::{FLAGS_SAVE, FormView, INVALID_HELP, MISSING_HELP, REQUIRED_HELP, SHEET_MARGIN};
use crate::layout::PAD;
use crate::state::State;

// Colors are in linear light.
/// The form's text, on its white sheet whatever the theme.
const INK: Color = Color { r: 0.012, g: 0.012, b: 0.015, a: 1.0 };
/// Why a form the document lets be filled in is read-only: saving it would change the catalog.
const CATALOG_BOUND: &str =
    "This form is read-only: it is stored in a way that can't be saved without changing the document's structure.";

/// What a placeholder says.
const MUTED: Color = Color { r: 0.15, g: 0.16, b: 0.18, a: 1.0 };
/// The box of a field that can be filled in: the light blue Adobe Reader highlights one with
/// (sRGB 222, 229, 255).
const FIELD: Color = Color { r: 0.730, g: 0.783, b: 1.0, a: 1.0 };
/// A field's edge, where it has one (checkboxes, comb cells, placeholders).
const EDGE: Color = Color { r: 0.35, g: 0.38, b: 0.45, a: 1.0 };
/// A button.
const BUTTON: Color = Color { r: 0.84, g: 0.87, b: 0.93, a: 1.0 };
/// Selected text in a field.
const SELECTION: Color = Color { r: 0.55, g: 0.68, b: 0.93, a: 0.6 };
/// The ring around the focused checkbox or radio button.
const FOCUS: Color = Color { r: 0.1, g: 0.35, b: 0.85, a: 1.0 };
/// The line around a required field.
const REQUIRED: Color = Color { r: 0.75, g: 0.18, b: 0.15, a: 1.0 };
/// A flagged field's box.
const FLAGGED: Color = Color { r: 1.0, g: 0.82, b: 0.8, a: 1.0 };
/// The line around a flagged field.
const FLAG_EDGE: Color = Color { r: 0.6, g: 0.02, b: 0.01, a: 1.0 };

/// How a node's container places it.
#[derive(Clone, Copy)]
enum Slot {
    /// In the flow of a column or row: its own width, or its content's.
    Flow,
    /// At its `x`/`y` in a positioned container.
    Position,
    /// At a point given (a header item), in form points.
    At([f32; 2]),
    /// A table cell: the column's width, or the room the fixed columns leave (None).
    Cell(Option<f32>),
}

struct Ctx<'a> {
    fv: &'a FormView,
    zoom: f32,
    /// Device pixels per point.
    scale: f32,
    /// The kit of the controls drawn by the kit (dropdowns): the form kit (light, field-colored).
    k: &'a Kit,
    /// The overlay layer, for an open dropdown's list.
    layer: RefCell<&'a mut Vec<El>>,
}

/// The form view's viewport, holding the sheet; an open dropdown's list goes in `layer`.
pub(super) fn form_document(s: &State, fv: &FormView, k: &Kit, layer: &mut Vec<El>) -> El {
    // The form's own controls are light, on its white sheet, whatever the theme.
    let light = super::kit::form_kit(FIELD);
    let c = Ctx { fv, zoom: s.zoom, scale: s.scale.get().max(1.0), k: &light, layer: RefCell::new(layer) };
    let z = s.zoom;
    let form = &fv.form;
    let width = form.width() * z;
    let mut sheet = col()
        .key("form-sheet")
        .w(fv.sheet_width() * z)
        .padding(SHEET_MARGIN * z)
        .fill(Color::WHITE)
        .shadow(1.0, 6.0, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.28 });
    if let Some(header) = form.header() {
        let mut band = el().key("form-header").w(width).h(header.height * z);
        for (id, at) in header.items {
            if let Some(e) = node(&c, id, Slot::At(at), None) {
                band = band.child(e);
            }
        }
        sheet = sheet.child(band);
    }
    let mut body = col().key("form-body").w(width);
    if let Some(root) = node(&c, form.root(), Slot::Flow, None) {
        body = body.child(root);
    }
    sheet = sheet.child(body);
    let content = col()
        .key("form-doc")
        .w((fv.sheet_width() * z + 2.0 * PAD).max(s.viewport[0]))
        .min_h(s.viewport[1])
        .padding(PAD)
        .items_center();
    // What's above the sheet (zooming keeps the point under the pointer by its height).
    let mut above = col().key("form-above").gap(PAD).items_center().on_layout(|s: &mut State, r| s.form_above = r[3]);
    if fv.catalog_bound {
        let why = text(CATALOG_BOUND).key("form-read-only").font(k.ty.body).color(k.c.text_muted);
        above = above.child(why.wrap().max_w(width.max(320.0)));
    }
    // The note's line is there while the form can be filled in, so flags coming and going
    // don't move the form.
    if fv.fillable() {
        let line = if k.ty.body.line_height > 0.0 { k.ty.body.line_height } else { k.ty.body.size * 1.25 };
        let slot = el().key("form-flags-slot").min_h(line).max_w(width.max(320.0));
        above = above.child(match fv.flags_note() {
            Some(note) => slot.child(
                text(format!("{note} {FLAGS_SAVE}")).key("form-flags").font(k.ty.body).color(k.c.text_muted).wrap(),
            ),
            None => slot,
        });
    }
    if fv.catalog_bound || fv.fillable() {
        above = above.pb(PAD);
    }
    let content = content.child(above).child(sheet);
    let scroll = s.scroll.clone();
    let bar = ScrollBarStyle::from_kit(k).thumb(k.c.icon_faint).thumb_hover(k.c.icon_muted).always_visible();
    el().key("viewport")
        .instant_changes()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll_xy()
        .on_layout(|s: &mut State, r| {
            s.viewport = [r[2], r[3]];
            s.refit();
        })
        .on_scroll_offset(move |p: ScrollPos| scroll.set(p.offset))
        .child(content)
        .scroll_bars_xy_styled(bar, bar.horizontal())
        .on_wheel(|s: &mut State, e: WheelEvent, tx| s.on_wheel(e, tx))
}

/// Node `id`'s element, placed in its container as `slot` says (a row's cells in `columns`);
/// None if it doesn't show.
fn node(c: &Ctx, id: NodeId, slot: Slot, columns: Option<&[Option<f32>]>) -> Option<El> {
    let form = &c.fv.form;
    let n = form.node(id);
    if !n.presence.takes_room() {
        return None;
    }
    let look = c.fv.look(id);
    let e = match n.kind {
        Kind::Subform | Kind::ExclGroup => container(c, id, &look, columns),
        Kind::Field => field(c, id, &look),
        Kind::Draw => draw(c, id, &look),
        Kind::PageSet | Kind::PageArea => return None,
    };
    let e = place(e, &look, slot, c.zoom, n.kind).key(c.fv.keys[&id].clone());
    Some(if n.presence == Presence::Invisible { e.opacity(0.0).a11y_hidden() } else { e })
}

/// Element `e` of a node that looks like `look`, sized and placed as `slot` says.
fn place(mut e: El, look: &Look, slot: Slot, z: f32, kind: Kind) -> El {
    match (slot, look.w) {
        (Slot::Cell(Some(w)), _) => e = e.w(w * z),
        (Slot::Cell(None), _) => e = e.grow(1.0).min_w(0.0),
        (_, Some(w)) => e = e.w(w * z),
        // A field or draw without a width is as wide as its content; a container without one
        // takes its column's width.
        (_, None) if matches!(kind, Kind::Field | Kind::Draw) => e = e.self_start(),
        (_, None) => {}
    }
    if let (Some(min), false) = (look.min_w, matches!(slot, Slot::Cell(_))) {
        e = e.min_w(min * z);
    }
    if let Some(h) = look.h {
        e = e.h(h * z);
    }
    if let Some(min) = look.min_h {
        e = e.min_h(min * z);
    }
    match slot {
        Slot::Position => {
            let [x, y] = look.start();
            e.absolute(x * z, y * z)
        }
        Slot::At([x, y]) => e.absolute(x * z, y * z),
        Slot::Flow | Slot::Cell(_) => e,
    }
}

/// `e` with margin `look.margin` inside its edges.
fn padded(e: El, look: &Look, z: f32) -> El {
    let m = look.margin;
    e.pl(m.left * z).pt(m.top * z).pr(m.right * z).pb(m.bottom * z)
}

/// A subform or exclusion group, laying out what it holds (a table row's cells in `columns`).
fn container(c: &Ctx, id: NodeId, look: &Look, columns: Option<&[Option<f32>]>) -> El {
    let form = &c.fv.form;
    let z = c.zoom;
    let children = form.node(id).children.clone();
    let flow = |e: El, slot: Slot| children.iter().filter_map(|&ch| node(c, ch, slot, None)).fold(e, El::child);
    let e = match &look.layout {
        Layout::Tb => flow(col(), Slot::Flow),
        Layout::LrTb => flow(row().flex_wrap().items_start(), Slot::Flow),
        Layout::Row => match columns {
            Some(columns) => {
                let mut r = row().w_full();
                let mut next = 0;
                for &ch in &children {
                    let slot = columns.get(next).map_or(Slot::Flow, |&w| Slot::Cell(w));
                    if let Some(e) = node(c, ch, slot, None) {
                        r = r.child(e);
                        next += 1;
                    }
                }
                r
            }
            None => flow(row().items_start(), Slot::Flow),
        },
        Layout::Table(columns) => {
            let mut t = col();
            if look.w.is_none() && !columns.is_empty() && columns.iter().all(Option::is_some) {
                t = t.w(columns.iter().flatten().sum::<f32>() * z);
            } else if look.w.is_none() {
                t = t.w_full();
            }
            for &ch in &children {
                let is_row = form.node(ch).kind == Kind::Subform && c.fv.look(ch).layout == Layout::Row;
                if let Some(e) = node(c, ch, Slot::Flow, is_row.then_some(columns.as_slice())) {
                    t = t.child(e);
                }
            }
            t
        }
        Layout::Position => {
            let mut b = flow(el(), Slot::Position);
            if look.h.is_none() {
                // As tall as what it holds reaches.
                let bottom = children
                    .iter()
                    .filter(|&&ch| form.node(ch).presence.takes_room())
                    .map(|&ch| {
                        let l = c.fv.look(ch);
                        l.start()[1] + l.h.or(l.min_h).unwrap_or(0.0)
                    })
                    .fold(0.0, f32::max);
                b = b.min_h(bottom * z);
            }
            b
        }
    };
    let e = if form.node(id).kind == Kind::ExclGroup { captioned(c, id, look, marked(c, id, e)) } else { e };
    padded(e, look, z)
}

/// Text style `font` at zoom `z`.
fn style(font: Font, z: f32) -> TextStyle {
    let base = TextStyle { size: font.size * z, weight: if font.bold { 600.0 } else { 400.0 }, ..type_::BODY };
    if font.italic { base.italic() } else { base }
}

/// sRGB color `rgb` in linear light.
fn srgb([r, g, b]: [u8; 3]) -> Color {
    let linear = |v: u8| rune::color::srgb_decode(f32::from(v) / 255.0);
    Color { r: linear(r), g: linear(g), b: linear(b), a: 1.0 }
}

/// The color of text in `font`.
fn ink(font: Font) -> Color {
    font.color.map_or(INK, srgb)
}

/// The box of field `id`: the highlight where it can be filled in, else its own fill (none if it
/// has none). A field only the document's permissions keep from being filled in is highlighted.
fn field_fill(c: &Ctx, id: NodeId, look: &Look) -> Color {
    if c.fv.form.is_read_only(id) { look.fill.map_or(Color::TRANSPARENT, srgb) } else { FIELD }
}

/// Rich text `t` as an element in `font` at zoom `z`.
fn rich_el(t: &RichText, font: Font, z: f32) -> El {
    let spans = t
        .runs
        .iter()
        .map(|r| {
            let mut span = Span::new(r.start, r.end);
            if let Some(bold) = r.bold {
                span.weight = Some(if bold { 600.0 } else { 400.0 });
            }
            // A span can't unset its text's italic: `font-style:normal` in an italic box stays italic.
            span.italic = r.italic == Some(true);
            span.size = r.size.map(|s| s * z);
            span
        })
        .collect();
    rich(t.text.clone(), spans).font(style(font, z)).color(ink(font))
}

fn text_align(a: Align) -> TextAlign {
    match a {
        Align::Left => TextAlign::Start,
        Align::Center => TextAlign::Center,
        Align::Right => TextAlign::End,
    }
}

/// A field: its caption beside (or above, or below) its value's box; a button's caption is
/// the button.
fn field(c: &Ctx, id: NodeId, look: &Look) -> El {
    let form = &c.fv.form;
    let z = c.zoom;
    let key = &c.fv.keys[&id];
    let control = form.control(id).unwrap_or(Control::Text { multi_line: false, comb: None });
    let caption = look.caption.as_ref().filter(|cap| cap.presence.takes_room());
    let name = caption.map(|cap| cap.text.text.clone()).or_else(|| form.node(id).name.clone()).unwrap_or_default();
    if control == Control::Button {
        // Its own fill and text color, or ours where it has no fill (its text color alone could be
        // the white of a button meant to be dark).
        let fill = look.fill.map(srgb);
        let label = caption.map(|cap| {
            let font = if fill.is_some() { cap.font } else { Font { color: None, ..cap.font } };
            // Wrapped as in Reader where it doesn't fit on one line.
            rich_el(&cap.text, font, z)
                .key(format!("{key}/caption"))
                .wrap()
                .align(TextAlign::Center)
                .min_w(0.0)
                .w_full()
        });
        let b = el().center().fill(fill.unwrap_or(BUTTON)).radius(3.0 * z).role("button").label(name);
        let b = if c.fv.presses(id) {
            b.focusable(true)
                .focus_ring(1.5 * z, 1.0 * z, FOCUS)
                .on_press_tx(move |s: &mut State, tx| s.press_form_button(id, tx))
        } else {
            b.disabled(true)
        };
        return padded(label.into_iter().fold(b, El::child), look, z);
    }
    // A hairline of the sheet between fields that abut.
    let value =
        value(c, id, look, control).grow(1.0).min_w(0.0).min_h(look.font.size * 1.4 * z).mr(0.75 * z).mb(0.75 * z);
    let value = marked(c, id, value);
    let e = if caption.is_some() { captioned(c, id, look, value) } else { row().child(value) };
    padded(e, look, z).label(name)
}

/// `e`, field `id`'s value box or radio group `id`'s buttons, marked if it's required and
/// flagged if it has a problem flagged (see `crate::form`).
fn marked(c: &Ctx, id: NodeId, e: El) -> El {
    let z = c.zoom;
    let e = e.key(format!("{}/field", c.fv.keys[&id]));
    match c.fv.flag(id) {
        Some(problem) => {
            let help = if problem == Problem::Missing { MISSING_HELP } else { INVALID_HELP };
            e.fill(FLAGGED).outline((1.5 * z).max(1.5), 0.0, FLAG_EDGE).help(help)
        }
        None if c.fv.required(id) => e.outline((0.75 * z).max(1.0), 0.0, REQUIRED).help(REQUIRED_HELP),
        None => e,
    }
}

/// `inner`, a field's value or a group's buttons, with node `id`'s caption beside (or above,
/// or below) it.
fn captioned(c: &Ctx, id: NodeId, look: &Look, inner: El) -> El {
    let z = c.zoom;
    let Some(cap) = look.caption.as_ref().filter(|cap| cap.presence.takes_room()) else { return inner };
    let mut label = rich_el(&cap.text, cap.font, z).key(format!("{}/caption", c.fv.keys[&id])).wrap();
    if cap.presence == Presence::Invisible {
        label = label.opacity(0.0);
    }
    match cap.placement {
        Placement::Left | Placement::Right | Placement::Inline => {
            let label = el().center_y().child(label);
            let label = match cap.reserve {
                Some(r) => label.w(r * z).min_w(0.0),
                None => label.pr(3.0 * z),
            };
            let inner = inner.grow(1.0).min_w(0.0);
            if cap.placement == Placement::Right {
                row().child(inner).child(label)
            } else {
                row().child(label).child(inner)
            }
        }
        Placement::Top | Placement::Bottom => {
            let label = match cap.reserve {
                Some(r) => el().h(r * z).child(label),
                None => el().child(label),
            };
            if cap.placement == Placement::Bottom {
                col().child(inner).child(label)
            } else {
                col().child(label).child(inner)
            }
        }
    }
}

/// Field `id`'s value as its control shows it.
fn value(c: &Ctx, id: NodeId, look: &Look, control: Control) -> El {
    let form = &c.fv.form;
    let z = c.zoom;
    let key = &c.fv.keys[&id];
    let shown = form.formatted_value(id).unwrap_or_default();
    let font = style(look.font, z);
    let color = ink(look.font);
    let value_text = |s: String| text(s).key(format!("{key}/value")).font(font).color(color);
    let field = field_fill(c, id, look);
    if c.fv.takes_input(id) {
        match control {
            Control::Text { comb: Some(cells), .. } if cells > 0 => {
                // The input takes the keys and presses over the cells, which show what it holds.
                let input = input(c, id, look, control)
                    .color(Color::TRANSPARENT)
                    .caret(Color::TRANSPARENT, Color::TRANSPARENT)
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full();
                let fill = if c.fv.flag(id).is_some() { FLAGGED } else { field };
                return el()
                    .w_full()
                    .child(comb_cells(&c.fv.texts[&id], cells, font, color, fill, z).key(format!("{key}/cells")))
                    .child(input);
            }
            Control::Text { .. } | Control::DateTime | Control::Numeric => {
                let multi = matches!(control, Control::Text { multi_line: true, .. });
                let b = el().fill(field).radius(2.0 * z).px(2.0 * z);
                let b = if multi { b.py(1.0 * z) } else { b.center_y() };
                return b.child(input(c, id, look, control));
            }
            Control::Choice => return choice(c, id, look),
            _ => {}
        }
    }
    match control {
        Control::Text { comb: Some(cells), .. } if cells > 0 => {
            let chars: Vec<char> = shown.chars().collect();
            let mut r = row().w_full().fill(field).label(shown.clone());
            for i in 0..cells {
                let cell = el()
                    .grow(1.0)
                    .min_w(0.0)
                    .center()
                    .border_sides([0.0, 0.0, 0.0, if i > 0 { 1.0 } else { 0.0 }], EDGE);
                let cell = match chars.get(i) {
                    Some(ch) => cell.child(text(ch.to_string()).font(font).color(color).a11y_hidden()),
                    None => cell,
                };
                r = r.child(cell);
            }
            r
        }
        Control::Text { multi_line: true, .. } => el()
            .fill(field)
            .radius(2.0 * z)
            .px(2.0 * z)
            .py(1.0 * z)
            .child(value_text(shown).wrap().align(text_align(look.align)).grow(1.0).min_w(0.0)),
        Control::Text { .. } | Control::DateTime | Control::Numeric => el()
            .fill(field)
            .radius(2.0 * z)
            .px(2.0 * z)
            .center_y()
            .child(value_text(shown).truncate().align(text_align(look.align)).grow(1.0).min_w(0.0)),
        Control::Choice => row()
            .fill(field)
            .radius(2.0 * z)
            .px(2.0 * z)
            .center_y()
            .child(value_text(shown).truncate().grow(1.0).min_w(0.0))
            .child(text("▾").font(font).color(MUTED).a11y_hidden()),
        Control::Check { round } => {
            let on = form.is_on(id);
            let size = look.font.size * 1.1 * z;
            let mut mark = el()
                .key(format!("{key}/box"))
                .size(size, size)
                .center()
                .fill(if field == Color::TRANSPARENT { Color::WHITE } else { field })
                .border(1.0, EDGE)
                .radius(if round { size / 2.0 } else { 1.5 * z })
                .role(if round { "radio" } else { "checkbox" })
                .checked(on);
            if c.fv.takes_input(id) {
                mark = mark
                    .focusable(true)
                    .focus_ring(1.5 * z, 1.0 * z, FOCUS)
                    .label(form.node(id).name.clone().unwrap_or_default())
                    .on_press_tx(move |s: &mut State, tx| s.press_form_check(id, tx));
            }
            if on {
                mark = mark.child(if round {
                    el().size(size * 0.5, size * 0.5).radius(size * 0.25).fill(INK)
                } else {
                    text("✓").font(TextStyle { size: size * 0.85, ..font }).color(INK).a11y_hidden()
                });
            }
            el().center().child(mark)
        }
        Control::Image | Control::Signature => {
            let what = if control == Control::Image { "Image field" } else { "Signature field" };
            el().center()
                .border(1.0, EDGE)
                .radius(2.0 * z)
                .child(text(what).font(TextStyle { size: 8.0 * z, ..type_::BODY }).color(MUTED))
        }
        Control::Button => el(),
    }
}

/// Field `id`'s text input (see `crate::form`): what's typed, or its value through its picture.
fn input(c: &Ctx, id: NodeId, look: &Look, control: Control) -> El {
    let z = c.zoom;
    let key = &c.fv.keys[&id];
    let multi = matches!(control, Control::Text { multi_line: true, .. });
    let e = text_input(&c.fv.texts[&id], style(look.font, z))
        .key(format!("{key}/value"))
        .label(field_name(c, id, look))
        .color(ink(look.font))
        .caret(ink(look.font), SELECTION)
        .align(text_align(look.align))
        .grow(1.0)
        .min_w(0.0)
        .on_edit(move |s: &mut State| s.form_text(id))
        .on_input_change(move |s: &mut State, _| s.limit_form_text(id))
        .on_focus_lost(move |s: &mut State, tx| s.commit_form_text(id, tx))
        .on_focus_change(move |s: &mut State, focused, tx| {
            if focused {
                s.enter_form_field(id, tx);
            }
        })
        .on_input_key(move |s: &mut State, e: &KeyEvent, _| {
            let esc = e.key == Key::Escape;
            if esc {
                s.revert_form_text(id);
            }
            esc
        });
    if multi {
        // Enter breaks the line, as in Reader.
        e.on_submit(move |s: &mut State, _| s.form_text(id).insert("\n"))
    } else {
        e.single_line().on_submit(move |s: &mut State, tx| s.commit_form_text(id, tx))
    }
}

/// What a screen reader calls field `id`: its caption's text, else its name.
fn field_name(c: &Ctx, id: NodeId, look: &Look) -> String {
    let caption = look.caption.as_ref().map(|cap| cap.text.text.clone()).filter(|t| !t.trim().is_empty());
    caption.or_else(|| c.fv.form.node(id).name.clone()).unwrap_or_default()
}

/// A comb's cells on `fill`, under its input `edit`: a character of it in each, a line between
/// each two, and while it has focus the selected cells tinted and the caret a line before its
/// cell.
fn comb_cells(edit: &TextEdit, cells: usize, font: TextStyle, color: Color, fill: Color, z: f32) -> El {
    let chars: Vec<char> = edit.text.chars().collect();
    let at = |byte: usize| edit.text.get(..byte).map_or(chars.len(), |t| t.chars().count());
    let (a, b) = (at(edit.anchor), at(edit.focus));
    let (from, to) = (a.min(b), a.max(b));
    let mut r = row().w_full().h_full().fill(fill).a11y_hidden();
    for i in 0..cells {
        let caret = edit.focused && from == to && (from == i || (i == cells - 1 && from >= cells));
        let caret_after = caret && from >= cells;
        let mut edges = [0.0, 0.0, 0.0, if i > 0 { 1.0 } else { 0.0 }];
        let mut edge = EDGE;
        if caret {
            edge = INK;
            edges = if caret_after { [0.0, 1.5 * z, 0.0, edges[3]] } else { [0.0, 0.0, 0.0, 1.5 * z] };
        }
        let mut cell = el().grow(1.0).min_w(0.0).h_full().center().border_sides(edges, edge);
        if edit.focused && (from..to).contains(&i) {
            cell = cell.fill(SELECTION);
        }
        if let Some(ch) = chars.get(i) {
            cell = cell.child(text(ch.to_string()).font(font).color(color));
        }
        r = r.child(cell);
    }
    r
}

/// Dropdown `id`: the kit's select, showing the display items and saving the saved one.
fn choice(c: &Ctx, id: NodeId, look: &Look) -> El {
    let form = &c.fv.form;
    let key = &c.fv.keys[&id];
    let items = form.items(id);
    let shown: Vec<String> = items.iter().map(|(display, _)| display.clone()).collect();
    let name = field_name(c, id, look);
    let select = Select::new(format!("{key}/list"), &shown)
        .appearance(SelectAppearance::Field)
        .fill()
        .label(name)
        .current(form.formatted_value(id).as_deref())
        .open(c.fv.open_list == Some(id))
        .on_toggle(move |s: &mut State| s.toggle_form_list(id))
        .on_close(move |s: &mut State| s.close_form_list())
        .on_choose(move |s: &mut State, display: &str, tx: &mut Tx| {
            if let Some((_, saved)) = items.iter().find(|(d, _)| d == display) {
                s.choose_form_item(id, saved.clone(), tx);
            }
        });
    let mut layer = c.layer.borrow_mut();
    el().center_y().child(select.build(c.k, &mut layer))
}

/// A draw: its text, image or line.
fn draw(c: &Ctx, id: NodeId, look: &Look) -> El {
    let z = c.zoom;
    let key = &c.fv.keys[&id];
    // Decoded once, when the form opened; None for one that didn't decode.
    match c.fv.images.get(&id) {
        Some(Some(image)) => {
            // Its box's width on screen, in device pixels (the fit may draw it narrower).
            let width = look.w.unwrap_or(0.0) * z * c.scale;
            let image = el().grow(1.0).min_w(0.0).pixels_fit(image.at_least(width), SurfaceFit::Fit);
            return padded(el().child(image), look, z);
        }
        Some(None) => return padded(el(), look, z),
        None => {}
    }
    let e = match c.fv.form.content(id) {
        Content::Text(t) => el().child(
            rich_el(&t, look.font, z)
                .key(format!("{key}/value"))
                .wrap()
                .align(text_align(look.align))
                .grow(1.0)
                .min_w(0.0),
        ),
        Content::Image(_) => el(),
        Content::Line { rising } => {
            let m = look.margin;
            let (w, h) = (look.w.unwrap_or(0.0), look.h.unwrap_or(0.0));
            let (x0, x1) = (m.left, (w - m.right).max(m.left));
            let (top, bottom) = (m.top, (h - m.bottom).max(m.top));
            let (y0, y1) = if rising { (bottom, top) } else { (top, bottom) };
            let shape = Shape::new().stroke(vec![[x0 * z, y0 * z], [x1 * z, y1 * z]], (0.7 * z).max(1.0), INK);
            return el().shape(shape);
        }
        Content::None => el(),
    };
    padded(e, look, z)
}
