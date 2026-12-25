//! App tests for the window itself: what it shows without a document, the names assistive technology
//! reads for its glyph buttons and pages, its icon and its id.

use super::*;

/// The empty window shows the logo at 305 × 90 pt (its PNG is 610 × 180 px, crisp at 2×), centered
/// above "No document open" and the hint, with an error line below them; in both themes.
#[test]
fn the_empty_window_shows_the_logo_above_the_two_lines() {
    for system_dark in [false, true] {
        let mut s = new_state(true);
        s.error = Some("Couldn't open x.pdf".into());
        let mut rt = Runtime::new(s, view, WINDOW, Env { system_dark, scale: 2.0 });
        rt.poll = Some(poll);
        setup(&mut rt.state, Arc::new(|| {}));
        settle(&mut rt);
        let drawn = |key: &str| rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
        let [x, y, w, h] = drawn("logo");
        assert_eq!([w, h], [305.0, 90.0], "dark {system_dark}");
        assert!((x + w / 2.0 - WINDOW.0 / 2.0).abs() < 0.5, "centered: {x}");
        let logo = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("logo")).unwrap();
        assert_eq!((logo.role, logo.label.as_deref()), ("img", Some("Pagurus PDF")));
        let below = |a: [f32; 4], b: [f32; 4]| a[1] + a[3] <= b[1];
        let (title, hint, error) = (drawn("empty-title"), drawn("empty-hint"), drawn("error"));
        assert!(below([x, y, w, h], title) && below(title, hint) && below(hint, error));
    }
}

/// The logo drawn is the theme's (dark wordmark on light, light on dark), and follows a switch
/// of the system's theme while the window is open.
#[test]
fn the_empty_window_logo_follows_the_theme() {
    let mut rt = Runtime::new(new_state(true), view, WINDOW, Env { system_dark: false, scale: 2.0 });
    setup(&mut rt.state, Arc::new(|| {}));
    settle(&mut rt);
    // Rune's atlas holds a slot for each image a frame has drawn.
    let (light, dark) = (crate::view::logo_pixels(false), crate::view::logo_pixels(true));
    assert!(rt.images.has_slot(light, 0) && !rt.images.has_slot(dark, 0), "the light theme's logo drawn");
    rt.set_system_dark(true);
    settle(&mut rt);
    assert!(rt.images.has_slot(dark, 0), "the dark theme's logo drawn");
}

#[test]
fn glyph_buttons_and_pages_have_names_a_screen_reader_can_say() {
    let rt = app();
    let tree = rt.accessibility_tree();
    let name = |key: &str| {
        let (_, n) =
            tree.nodes.iter().find(|(_, n)| n.author_id() == Some(key)).unwrap_or_else(|| panic!("{key} in the tree"));
        n.label().unwrap_or_default().to_string()
    };
    assert_eq!(name("prev"), "Previous page");
    assert_eq!(name("next"), "Next page");
    assert_eq!(name("zoomout"), "Zoom out");
    assert_eq!(name("zoomin"), "Zoom in");
    assert_eq!(name("page0"), "Page 1");
    // The glyph a button draws isn't read out as a label of its own.
    let glyphs: Vec<_> =
        tree.nodes.iter().filter_map(|(_, n)| n.label()).filter(|l| ["‹", "›", "−", "+"].contains(&&**l)).collect();
    assert!(glyphs.is_empty(), "glyphs in the tree: {glyphs:?}");
}

/// The app id the window reports (Wayland `app_id`, X11 `WM_CLASS`) is the one the desktop entry,
/// icons and metainfo are named after, and a valid D-Bus-style id as the desktop entry spec asks:
/// two or more dot-separated elements of `[A-Za-z0-9_-]`, none empty or starting with a digit.
/// Rune decodes the window icon's bytes when it's set, so a broken or missing render fails here
/// rather than leaving the window without an icon.
#[test]
fn app_icon_is_an_image_rune_reads() {
    rune::set_app_icon(APP_ICON).unwrap();
}

#[test]
fn app_id_is_the_desktop_entry_id() {
    assert_eq!(APP_ID, "io.github.jstucke.PagurusPDF");
    let elements: Vec<&str> = APP_ID.split('.').collect();
    assert!(elements.len() >= 2 && APP_ID.len() <= 255);
    for e in elements {
        assert!(!e.is_empty() && !e.starts_with(|c: char| c.is_ascii_digit()), "{e:?}");
        assert!(e.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'), "{e:?}");
    }
}
