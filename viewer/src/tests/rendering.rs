//! App tests for rendering (see `schedule`): what's rendered as a document opens and as the zoom
//! or the page changes, and the text of pages far from the view being let go.

use super::*;

#[test]
fn opens_at_fit_width_and_renders_the_visible_pages() {
    let rt = app();
    let s = &rt.state;
    // The widest page (the landscape page 3) fills the width; the others are centered.
    let wide = rect(&rt, "page2");
    let v = rect(&rt, "viewport");
    assert!((wide[2] - (v[2] - 2.0 * PAD)).abs() < 2.0, "fit width: page {wide:?} in {v:?}");
    let narrow = rect(&rt, "page0");
    assert!((narrow[0] + narrow[2] / 2.0 - (v[0] + v[2] / 2.0)).abs() < 1.0, "centered: {narrow:?} in {v:?}");
    let slot = &s.doc.as_ref().unwrap().pages[0];
    assert!((slot.rendered_scale() - s.zoom * 2.0).abs() < 0.05, "sharp at 2x: {}", slot.rendered_scale());
    assert!(slot.text.is_some(), "text layer ready");
}

#[test]
fn a_zoom_during_a_render_rerenders_once_that_render_finishes() {
    let mut rt = app();
    let page = rt.state.per_doc.page;
    rt.state.workers.as_ref().unwrap().start_render_for_test(page);
    // Two steps (121% -> 150%): enough change to need a sharper render.
    command(&mut rt, '=');
    command(&mut rt, '=');
    settle(&mut rt);
    let want = rt.state.zoom * 2.0;
    let have = |rt: &Runtime<State>| rt.state.doc.as_ref().unwrap().pages[page].rendered_scale();
    assert!((have(&rt) - want).abs() / want > 0.15, "still busy with the old render");
    rt.state.workers.as_ref().unwrap().finish_render_for_test(page);
    settle(&mut rt);
    assert!((have(&rt) - want).abs() / want < 0.15, "sharp after it finished: {} vs {want}", have(&rt));
}

#[test]
fn far_pages_release_their_text_unless_a_copy_waits_for_it() {
    let mut rt = app();
    // Shrink the view so that only page 1 counts as near.
    rt.state.viewport = [WINDOW.0, 200.0];
    rt.state.doc.as_mut().unwrap().pages.iter_mut().for_each(|p| p.text = None);
    command(&mut rt, 'a');
    rt.frame(1.0 / 60.0);
    let all = copied(&mut rt);
    assert!(all.ends_with("9813083220"), "the copy waited for every page: {all:?}");
}
