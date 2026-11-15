//! The document: pages with their images and selection highlights, in the scrolling viewport
//! that takes drags, the wheel (Ctrl+wheel zoom, page turns in Single page) and (on macOS) pinches.

#[cfg(target_os = "macos")]
use rune::MagnifyEvent;
use rune::{Color, Cursor, Drag, El, PointerButton, ScrollPos, Shape, Tx, WheelEvent, canvas, el};

use crate::schedule::AHEAD;
use crate::selection::page_range;
use crate::state::{Doc, State};
use crate::tool::Tool;

const HIGHLIGHT: Color = Color { r: 0.22, g: 0.47, b: 1.0, a: 0.32 };

pub(super) fn document(s: &State, doc: &Doc) -> El {
    let lay = s.layout().expect("a document has a layout");
    let visible = s.visible().unwrap_or((0, 0));
    let sel = s.sel.filter(|x| !x.is_empty()).map(|x| x.ordered());
    let cursor = if s.panning() {
        Cursor::Grabbing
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
        .on_drag(|s: &mut State, d: &mut Drag, tx: &mut Tx| s.on_doc_drag(d, tx));
    for i in lay.shown.clone() {
        let slot = &doc.pages[i];
        let [x, y, w, h] = lay.rects[i];
        let mut page = el()
            .key(format!("page{i}"))
            .label(format!("Page {}", i + 1))
            .absolute(x, y)
            .size(w, h)
            .fill(Color::WHITE)
            .shadow(1.0, 6.0, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.28 })
            .pixels(&slot.pixels);
        // Highlights only near the viewport: a select-all must not draw 300 pages of them.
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
        .on_scroll_offset(move |p: ScrollPos| scroll.set(p.offset))
        .on_wheel(|s: &mut State, e: WheelEvent, tx| s.on_wheel(e, tx));
    // Off macOS, Rune turns Ctrl+wheel into a pinch with the opposite sign of a mouse wheel and
    // 0.6x/1.6x per notch, so only real (macOS) trackpad pinches take this path.
    #[cfg(target_os = "macos")]
    let viewport = viewport.on_magnify(|s: &mut State, e: MagnifyEvent, tx| {
        s.set_zoom(s.zoom * (1.0 + e.delta), Some([e.x, e.y]), tx);
        true
    });
    viewport.child(content)
}
