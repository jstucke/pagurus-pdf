//! `cargo xtask icons`: renders the app icon and the logo from their SVGs to the PNGs committed
//! under `assets/icons/`.

use std::path::Path;

use resvg::{tiny_skia, usvg};

/// The app icon's square sizes in px: the hicolor theme's usual ones, 256 px for the window icon
/// (`rune::set_app_icon`) and the AppImage's top-level icon.
const ICON_SIZES: [u32; 8] = [16, 24, 32, 48, 64, 128, 256, 512];
/// The logo's width in px: twice the 305 pt it's shown at in the empty window, so it's crisp at a
/// scale of 2. Its height follows the SVG's aspect ratio (1220 × 360: 180 px).
const LOGO_WIDTH: u32 = 610;

/// Renders every PNG and writes it under `root`, replacing what's there.
pub fn write(root: &Path) -> Result<(), String> {
    let dir = root.join("assets/icons");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for r in render_all(root)? {
        let path = root.join(&r.path);
        std::fs::write(&path, &r.png).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("{}", r.path);
    }
    Ok(())
}

/// One PNG to render: its path under the workspace root and its pixels, encoded.
pub struct Render {
    pub path: String,
    pub png: Vec<u8>,
}

/// The icon at each of [`ICON_SIZES`] and the logo at [`LOGO_WIDTH`] (with a dark wordmark for
/// light themes, and with a light one for dark themes), from the SVGs under `root`.
pub fn render_all(root: &Path) -> Result<Vec<Render>, String> {
    let icon = load(&root.join("assets/pagurus-pdf-icon.svg"))?;
    let logo = load(&root.join("assets/pagurus-pdf-logo.svg"))?;
    let logo_dark = load(&root.join("assets/pagurus-pdf-logo-dark.svg"))?;
    let size = icon.size();
    if size.width() != size.height() {
        return Err(format!("the app icon isn't square: {} × {}", size.width(), size.height()));
    }
    let mut renders = Vec::new();
    for size in ICON_SIZES {
        renders.push(Render { path: format!("assets/icons/pagurus-pdf-icon-{size}.png"), png: render(&icon, size)? });
    }
    renders.push(Render { path: "assets/icons/pagurus-pdf-logo@2x.png".into(), png: render(&logo, LOGO_WIDTH)? });
    renders.push(Render {
        path: "assets/icons/pagurus-pdf-logo-dark@2x.png".into(),
        png: render(&logo_dark, LOGO_WIDTH)?,
    });
    Ok(renders)
}

fn load(path: &Path) -> Result<usvg::Tree, String> {
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    usvg::Tree::from_data(&data, &usvg::Options::default()).map_err(|e| format!("{}: {e}", path.display()))
}

/// `tree` scaled to `width` px wide, its height following its aspect ratio, as a PNG.
fn render(tree: &usvg::Tree, width: u32) -> Result<Vec<u8>, String> {
    let size = tree.size();
    let scale = width as f32 / size.width();
    let height = (size.height() * scale).round() as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or("empty image")?;
    resvg::render(tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    pixmap.encode_png().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `assets/icons/` holds only what `cargo xtask icons` renders: no PNG left over from a
    /// size or name that's gone.
    #[test]
    fn no_leftover_files_in_assets_icons() {
        let root = crate::workspace_root();
        let mut rendered: Vec<String> = render_all(&root).unwrap().into_iter().map(|r| r.path).collect();
        rendered.sort();
        let mut present: Vec<String> = std::fs::read_dir(root.join("assets/icons"))
            .unwrap()
            .map(|e| format!("assets/icons/{}", e.unwrap().file_name().to_string_lossy()))
            .collect();
        present.sort();
        assert_eq!(present, rendered);
    }

    /// The committed PNGs are what `cargo xtask icons` renders from the SVGs today, so a changed
    /// SVG (or a changed size) fails until the PNGs are rendered and committed again. Compared as
    /// decoded pixels, so a PNG encoder that compresses differently doesn't fail it.
    #[test]
    fn committed_icons_match_a_fresh_render() {
        let root = crate::workspace_root();
        let renders = render_all(&root).unwrap();
        let mut paths: Vec<&str> = renders.iter().map(|r| r.path.as_str()).collect();
        paths.sort();
        assert_eq!(
            paths,
            [
                "assets/icons/pagurus-pdf-icon-128.png",
                "assets/icons/pagurus-pdf-icon-16.png",
                "assets/icons/pagurus-pdf-icon-24.png",
                "assets/icons/pagurus-pdf-icon-256.png",
                "assets/icons/pagurus-pdf-icon-32.png",
                "assets/icons/pagurus-pdf-icon-48.png",
                "assets/icons/pagurus-pdf-icon-512.png",
                "assets/icons/pagurus-pdf-icon-64.png",
                "assets/icons/pagurus-pdf-logo-dark@2x.png",
                "assets/icons/pagurus-pdf-logo@2x.png",
            ]
        );
        let stale: Vec<&str> = renders
            .iter()
            .filter(|r| {
                let committed = std::fs::read(root.join(&r.path)).ok().and_then(|b| decode(&b));
                committed.is_none() || committed != decode(&r.png)
            })
            .map(|r| r.path.as_str())
            .collect();
        assert!(stale.is_empty(), "stale or missing (run `cargo xtask icons` and commit them): {stale:?}");
    }

    /// The PNG's size and premultiplied pixels.
    fn decode(png: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
        let p = tiny_skia::Pixmap::decode_png(png).ok()?;
        Some((p.width(), p.height(), p.data().to_vec()))
    }
}
