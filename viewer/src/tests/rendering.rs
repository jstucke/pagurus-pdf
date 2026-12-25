//! App tests for rendering (see `schedule`): what's rendered as a document opens and as the zoom
//! or the page changes, and the images and text of pages far from the view being let go.

use super::pages::SIX_PAGES;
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
fn a_page_far_from_view_releases_its_image_and_text() {
    let mut rt = app_on(SIX_PAGES);
    let has = |rt: &Runtime<State>| {
        let page = &rt.state.doc.as_ref().unwrap().pages[0];
        (page.rendered_scale() > 0.0, page.text.is_some())
    };
    assert_eq!(has(&rt), (true, true), "page 1 is in view");
    key(&mut rt, Key::End);
    settle(&mut rt);
    assert_eq!(has(&rt), (false, false), "page 1 is far away");
    key(&mut rt, Key::Home);
    settle(&mut rt);
    assert_eq!(has(&rt), (true, true), "back in view");
}

#[test]
fn a_far_page_keeps_its_text_while_a_copy_waits() {
    let mut rt = app_on(SIX_PAGES);
    let text = rt.state.doc.as_ref().unwrap().pages[0].text.clone();
    assert!(text.is_some());
    key(&mut rt, Key::End);
    settle(&mut rt);
    command(&mut rt, 'a');
    // Page 1's text has arrived for the copy, page 4's hasn't yet. Scheduled by hand, as a frame
    // would extract the rest and copy at once.
    let pages = &mut rt.state.doc.as_mut().unwrap().pages;
    pages[0].text = text;
    pages[3].text = None;
    rt.state.per_doc.copy_pending = true;
    rt.state.schedule();
    assert!(rt.state.doc.as_ref().unwrap().pages[0].text.is_some(), "kept for the copy");
    rt.state.per_doc.copy_pending = false;
    rt.state.schedule();
    assert!(rt.state.doc.as_ref().unwrap().pages[0].text.is_none(), "released without one");
}

#[test]
fn a_copy_waits_for_the_text_of_every_page() {
    let mut rt = app();
    rt.state.doc.as_mut().unwrap().pages.iter_mut().for_each(|p| p.text = None);
    command(&mut rt, 'a');
    rt.frame(1.0 / 60.0);
    let all = copied(&mut rt);
    assert!(all.ends_with("9813083220"), "the copy waited for every page: {all:?}");
}
