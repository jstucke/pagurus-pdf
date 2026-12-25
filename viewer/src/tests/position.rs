//! App tests for positions as page points (see `position`): reading one where the view is, and scrolling
//! to one.

use super::*;
use crate::layout::GAP;
use crate::position::Position;

#[test]
fn the_position_at_the_views_top_left_after_home_is_just_above_and_left_of_the_first_page() {
    let mut rt = app();
    key(&mut rt, Key::End);
    key(&mut rt, Key::Home);
    settle(&mut rt);
    let z = rt.state.zoom;
    let doc = rt.state.doc.as_ref().unwrap();
    // Fit width puts PAD left of the widest page (the landscape one); the first page is
    // narrower and centered. Home leaves half the gap above it.
    let left = (doc.max_w - doc.pages[0].size[0]) / 2.0 + PAD / z;
    let pos = rt.state.here().expect("a position");
    assert_eq!(pos.page, 0);
    assert!((pos.point.x as f32 + left).abs() < 1.0 / z, "{pos:?} at zoom {z}");
    assert!((pos.point.y as f32 + GAP / 2.0 / z).abs() < 1.0 / z, "{pos:?} at zoom {z}");
}

#[test]
fn a_position_read_at_a_viewport_point_scrolls_back_to_where_the_view_is() {
    for single in [false, true] {
        let mut rt = app();
        if single {
            click_on(&mut rt, "singlepage");
        }
        let v = rect(&rt, "viewport");
        let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
        for zoom_ins in [0, 2, 3] {
            for _ in 0..zoom_ins {
                command(&mut rt, '=');
            }
            settle(&mut rt);
            // Into the document, and sideways where it's wider than the view.
            type_key(&mut rt, "h", Mods::default());
            drag(&mut rt, mid, &[(mid.0 - 80.0, mid.1 - 250.0)]);
            let scroll = rt.state.scroll.get();
            for at in [[0.0, 0.0], [v[2] / 2.0, v[3] / 3.0], [v[2] - 1.0, v[3] - 1.0]] {
                let pos = rt.state.position_at(at).expect("a position");
                let back = rt.state.scroll_for(pos, at).expect("a scroll offset");
                let off = (back[0] - scroll[0]).abs().max((back[1] - scroll[1]).abs());
                assert!(
                    off < 0.01,
                    "single {single}, zoom {}, at {at:?}: {pos:?} scrolls to {back:?}, not {scroll:?}",
                    rt.state.zoom
                );
            }
        }
    }
}

#[test]
fn in_single_page_the_scroll_for_any_pages_corner_is_past_the_gray_margin_whichever_page_shows() {
    let mut rt = single_page_zoomed_in();
    for shown in [0, 2] {
        if shown > 0 {
            key(&mut rt, Key::End);
            settle(&mut rt);
        }
        assert_eq!(shown_page(&rt), shown);
        for page in 0..3 {
            let corner = Position { page, point: Point::new(0.0, 0.0) };
            assert_eq!(
                rt.state.scroll_for(corner, [0.0, 0.0]),
                Some([PAD, PAD]),
                "page {page} with page {shown} shown"
            );
        }
    }
}
