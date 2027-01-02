//! The document: pages with their images, selection highlights, links, comments and
//! signature fields' spots, in the scrolling viewport that takes drags, the wheel (Ctrl+wheel zoom,
//! page turns in Single page) and (on macOS) pinches.
//!
//! In Continuous every page is an element, in view or not, though only those near the viewport hold
//! images, links and the like. A document of 5,000 pages takes about 2.5 ms a frame that way
//! (release build); should longer ones get slow, Rune's virtual rows would build only what shows.

use pdfcore::{Action, Comment, Link, Rect};
#[cfg(target_os = "macos")]
use rune::MagnifyEvent;
use rune::{Color, Cursor, Drag, El, PointerButton, ScrollPos, Shape, Tx, WheelEvent, canvas, el};
use rune_kit::{Kit, ScrollBar, ScrollBarStyle};

use super::comment_menu::comment_context_menu;
use super::marks::mark_context_menu;
use super::theme::PAGE_SHADOW;
use crate::annotations::AnnotationId;
use crate::comments::{self, CommentId, MenuFrom};
use crate::empty_fields;
use crate::links::LinkId;
use crate::schedule::AHEAD;
use crate::selection::{DragMode, page_range};
use crate::signature_list::{RowId, signed_by};
use crate::signature_spots::{self, PageSpot};
use crate::state::{Doc, State};
use crate::tool::Tool;

const HIGHLIGHT: Color = Color { r: 0.22, g: 0.47, b: 1.0, a: 0.32 };
/// The box dragged for a signature: the highlight's blue, fainter, and its border.
const BOX_FILL: Color = Color { a: 0.14, ..HIGHLIGHT };
const BOX_BORDER: Color = Color { a: 1.0, ..HIGHLIGHT };

/// The document's viewport and pages; the Mark menu, while open on the selection, and a
/// comment's menu go into `layer`.
pub(super) fn document(s: &State, doc: &Doc, k: &Kit, layer: &mut Vec<El>) -> El {
    let lay = s.layout().expect("a document has a layout");
    let visible = s.visible().unwrap_or((0, 0));
    let sel = s.per_doc.sel.filter(|x| !x.is_empty()).map(|x| x.ordered());
    let cursor = if s.panning() {
        Cursor::Grabbing
    } else if s.presses_place() {
        Cursor::Crosshair
    } else if s.per_doc.over_annotation && s.per_doc.drag == DragMode::None {
        Cursor::Pointer
    } else if s.is_placing() && s.per_doc.drag == DragMode::None {
        match (s.hand_drags(), s.per_doc.over_place) {
            (true, _) => Cursor::Grab,
            (false, true) => Cursor::Crosshair,
            (false, false) => Cursor::Default,
        }
    } else {
        match s.gesture_tool() {
            Tool::Hand => Cursor::Grab,
            Tool::Select => s.select_cursor(),
        }
    };
    let mut content = el()
        .key("doc")
        // At least as tall as the viewport, so the cursor and drags reach below short documents.
        .size(lay.size[0], lay.size[1].max(s.viewport[1]))
        .cursor(cursor)
        .on_pointer_move_local(|s: &mut State, p, tx| s.pointer_moved(p.x, p.y, tx))
        // Middle drags pan here instead of starting Rune's middle-click autoscroll.
        .pointer_buttons([PointerButton::Middle])
        .on_drag(|s: &mut State, d: &mut Drag, tx: &mut Tx| s.on_doc_drag(d, tx))
        // A right-click inside the selection opens the Mark menu, also over a comment; on a
        // comment elsewhere, the comment's menu.
        .on_secondary_press_local(|s: &mut State, p, tx| {
            s.open_menu_at(p.x, p.y, p.window(), tx);
        });
    let pressed = s.per_doc.annotation_gesture.and_then(|g| g.element());
    for i in lay.shown.clone() {
        let slot = &doc.pages[i];
        let [x, y, w, h] = lay.rects[i];
        let mut page = el()
            .key(format!("page{i}"))
            .label(format!("Page {}", i + 1))
            .absolute(x, y)
            .size(w, h)
            .fill(Color::WHITE)
            .shadow(PAGE_SHADOW.0, PAGE_SHADOW.1, PAGE_SHADOW.2)
            .pixels(&slot.pixels);
        // Highlights, links and comments only near the viewport: a select-all must not draw 300
        // pages of them.
        let near = i + AHEAD >= visible.0 && i <= visible.1 + AHEAD;
        if let (Some((a, b)), Some(text), true) = (sel, &slot.text, near)
            && (a.page..=b.page).contains(&i)
        {
            let quads = text.quads(page_range(i, a, b, text.len()));
            if !quads.is_empty() {
                let shape = quads.iter().fold(Shape::new(), |shape, q| {
                    shape.fill(q.iter().map(|p| [p.x as f32, p.y as f32]).collect::<Vec<_>>(), HIGHLIGHT)
                });
                page = page.child(canvas(shape.view_box(slot.size[0], slot.size[1])).absolute(0.0, 0.0).size(w, h));
            }
        }
        // Links, comments and signature fields' spots near the viewport (the open card's comment among
        // them, as the card shows only while it's in view), and the one a gesture under way
        // started on wherever it is, so that the gesture's events keep coming. In the page's
        // annotation order: the element on top, whose tooltip shows, is the annotation drawn on
        // top; a spot the page doesn't list goes under them all. In placing mode, only empty
        // signature fields react.
        let reacts = |id: AnnotationId| (near && s.reacts(id)) || pressed == Some(id);
        let mut annots: Vec<(Option<usize>, Vec<El>)> = Vec::new();
        for (index, link) in slot.links.iter().enumerate() {
            let id = LinkId { page: i, index };
            if reacts(AnnotationId::Link(id)) {
                annots.push((Some(link.order), (0..link.quads.len()).map(|q| link_el(s, id, link, q)).collect()));
            }
        }
        for comment in &slot.comments {
            let id = CommentId { page: i, order: comment.order };
            let mut els = Vec::new();
            if let (true, Some(anchor)) = (near && s.per_doc.card == Some(id), comments::card_anchor(comment)) {
                els.push(card_anchor_el(s, id, anchor));
            }
            if reacts(AnnotationId::Comment(id)) {
                let boxes = s.comment_boxes(comment).into_iter().enumerate();
                els.extend(boxes.map(|(k, bounds)| comment_el(s, id, comment, k, bounds)));
            }
            annots.push((Some(comment.order), els));
        }
        for spot in s.per_doc.signature_list.spots_on(i) {
            if reacts(AnnotationId::SignatureField(spot.id)) {
                annots.push((spot.order, signature_field_els(s, spot)));
            }
        }
        // Stable: spots the page doesn't list stay in the list's order.
        annots.sort_by_key(|(order, _)| *order);
        for (_, els) in annots {
            for e in els {
                page = page.child(e);
            }
        }
        if let Some((_, area)) = s.dragged_box().filter(|(on, _)| *on == i) {
            page = page.child(box_el(s, area));
        }
        content = content.child(page);
    }
    let scroll = s.scroll.clone();
    let viewport = el()
        .key("viewport")
        // Rune springs layout changes by default. Pages that grow or shrink with a zoom while
        // the scroll offset jumps would slide back into place after it; land them at once.
        .instant_changes()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll_xy()
        .on_layout(|s: &mut State, r| {
            s.viewport = [r[2], r[3]];
            s.refit();
        })
        .on_scroll_offset(move |p: ScrollPos| scroll.set(p.offset));
    // Shown, also at rest, while the pages don't fit the view (each bar on its own axis), over
    // the viewport's edges: at the fits that's the gray margin, so the bars take no room from
    // the pages. The wheel (and the pinch) go on the area holding the viewport and its bars, so
    // a wheel over a bar zooms and turns pages as one over the pages does.
    let bar = ScrollBarStyle::from_kit(k).thumb(k.c.icon_faint).thumb_hover(k.c.icon_muted).always_visible();
    let area = viewport
        .child(content)
        .scroll_bars_xy_styled(bar, bar.horizontal())
        .on_wheel(|s: &mut State, e: WheelEvent, tx| s.on_wheel(e, tx));
    // Off macOS, Rune turns Ctrl+wheel into a pinch with the opposite sign of a mouse wheel and
    // 0.6x/1.6x per notch, so only real (macOS) trackpad pinches take this path.
    #[cfg(target_os = "macos")]
    let area = area.on_magnify(|s: &mut State, e: MagnifyEvent, tx| {
        s.set_zoom(s.zoom * (1.0 + e.delta), Some([e.x, e.y]), tx);
        true
    });
    let area = mark_context_menu(s, area, k, layer);
    comment_context_menu(s, area, MenuFrom::Page, k, layer)
}

/// Link `id`'s quad `quad` (`link`) over its page (see [`annotation_el`]), with the link's
/// tooltip. The first quad also stands for the link in the accessibility tree; the others would
/// only repeat it. The element is the quad's bounds: a quad at an angle (rare) shows the tooltip
/// in their corners, though a press there is on whatever is under it (see `annotations`).
fn link_el(s: &State, id: LinkId, link: &Link, quad: usize) -> El {
    // Named by where it leads; the tooltip says so too, and how to open a web address at once.
    let (label, help, row) = match &link.action {
        Action::Jump(dest) => (format!("Link to page {}", dest.page + 1), format!("Page {}", dest.page + 1), None),
        Action::Open(address) => {
            (address.as_str().to_string(), address.as_str().to_string(), Some(super::OPEN_AT_ONCE))
        }
    };
    let e = annotation_el(s, AnnotationId::Link(id), link.quads[quad].bounds())
        .key(format!("link{}-{}-{quad}", id.page, id.index));
    let e = if quad == 0 { e.role("link").label(label) } else { e.a11y_hidden() };
    let e = e.help(help);
    if let Some(row) = row { e.help_row(row) } else { e }
}

/// Comment `id`'s element `k` (`comment`) over its page, covering `bounds` (see [`annotation_el`] and
/// [`State::comment_boxes`]), with its tooltip: who wrote it and when, the start of its text and
/// how many replies it has; none while its card is open, which says all that. The first element
/// also stands for the comment in the accessibility tree, named by its kind and author, the file
/// it carries and its text the description; the card it opens anchors to it.
fn comment_el(s: &State, id: CommentId, comment: &Comment, k: usize, bounds: Rect) -> El {
    let e = annotation_el(s, AnnotationId::Comment(id), bounds).key(comments::element_key(id, k));
    let e = match (k, comments::description(comment)) {
        (0, Some(description)) => e.role("button").label(comments::name(comment)).description(description),
        (0, None) => e.role("button").label(comments::name(comment)),
        _ => e.a11y_hidden(),
    };
    if s.per_doc.card == Some(id) {
        return e;
    }
    with_tooltip(e, comments::tooltip_rows(comment))
}

/// A signature field's spot `spot` over its page (see [`annotation_el`]), with its tooltip: who
/// signed and the result, or on an empty one that a click signs or why it can't. Assistive tech
/// reads it as a button named by who signed, or by the empty field, the rest its description.
fn signature_field_els(s: &State, spot: PageSpot) -> Vec<El> {
    let key = signature_spots::element_key(spot.id);
    let e = annotation_el(s, AnnotationId::SignatureField(spot.id), spot.rect);
    let i = match spot.id.row {
        RowId::Signature(i) => i,
        RowId::EmptyField(i) => {
            let Some(field) = s.per_doc.signature_list.empty_fields().get(i) else { return vec![e.key(key)] };
            let blocked = s.field_signing_blocked();
            let named = |e: El| {
                e.role("button")
                    .label(empty_fields::spot_name(&field.spot))
                    .description(blocked.unwrap_or(empty_fields::CLICK_TO_SIGN))
            };
            let help = empty_fields::tooltip(blocked);
            if blocked.is_none() {
                return vec![named(e).key(key).help(help)];
            }
            // Rune gives an unavailable element no clicks or drags, and these are the page's: they
            // go to one of its own over the button, which assistive tech doesn't see.
            let button = named(over_page(s, spot.rect)).key(format!("{key}-button")).aria_disabled(true);
            return vec![button, e.key(key).help(help).a11y_hidden()];
        }
    };
    let e = e.key(key);
    let Some(row) = s.per_doc.signature_list.rows().get(i) else { return vec![e] };
    let e = e.role("button").label(signed_by(&row.signature)).description(signature_spots::description(row));
    vec![with_tooltip(e, signature_spots::tooltip_rows(row))]
}

/// `e` with a tooltip of `rows`, if there are any: the first, then the others under it.
fn with_tooltip(e: El, rows: Vec<String>) -> El {
    let mut rows = rows.into_iter();
    match rows.next() {
        Some(first) => rows.fold(e.help(first), El::help_row),
        None => e,
    }
}

/// What comment `id`'s card opens beside: an element over `area` (page points) that takes
/// nothing, so that the comment's own elements can be stretches of a drawing (see
/// [`comments::card_anchor`]).
fn card_anchor_el(s: &State, id: CommentId, area: Rect) -> El {
    over_page(s, area).key(comments::card_anchor_key(id)).a11y_hidden()
}

/// An element over `area` of its page (page points).
fn over_page(s: &State, area: Rect) -> El {
    el().absolute(area.x0 as f32 * s.zoom, area.y0 as f32 * s.zoom)
        .size(area.width() as f32 * s.zoom, area.height() as f32 * s.zoom)
}

/// The box being dragged for a visible signature, over `area` of its page (page points).
fn box_el(s: &State, area: Rect) -> El {
    over_page(s, area).key("placing-box").fill(BOX_FILL).border(1.0, BOX_BORDER).a11y_hidden()
}

/// An element of annotation `id` over its page, covering `area` (page points): it takes presses
/// and drags there, which go to [`State::on_annotation_drag`] in doc points.
fn annotation_el(s: &State, id: AnnotationId, area: Rect) -> El {
    // Where it starts on its page at zoom `z`.
    let start = move |z: f32| [area.x0 as f32 * z, area.y0 as f32 * z];
    let [x, y] = start(s.zoom);
    el().absolute(x, y)
        .size((area.x1 - area.x0) as f32 * s.zoom, (area.y1 - area.y0) as f32 * s.zoom)
        .pointer_buttons([PointerButton::Middle])
        .on_background_press(move |s: &mut State, tx: &mut Tx| s.press_annotation(id, tx))
        .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| {
            let inside = (0.0..=d.w).contains(&d.x) && (0.0..=d.h).contains(&d.y);
            // From the element's points to the doc element's.
            // None once an edit during the drag took the page.
            if let Some(page) = s.layout().and_then(|lay| lay.rects.get(id.page()).copied()) {
                let [x, y] = start(s.zoom);
                let [x, y] = [page[0] + x, page[1] + y];
                (d.x, d.y, d.start_x, d.start_y) = (d.x + x, d.y + y, d.start_x + x, d.start_y + y);
            }
            s.on_annotation_drag(id, d, inside, tx);
        })
}
