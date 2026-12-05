//! The form view (see the glossary, ADR 0008): a dynamic form within the subset shows its
//! fields, text and sections in place of its pages (`view::form` draws it), read-only for now.
//!
//! A document in the form view can only have its form filled in: page edits, comments and
//! attached files are blocked, saying why, and so are printing (it would print the placeholder
//! page), the view modes, the tools and page navigation. Zoom works; Fit width fits the form.
//! A dynamic form outside the subset shows its pages, as before.

use std::borrow::Cow;
use std::collections::HashMap;

use pdfcore::Document;
use rune::{Pixels, Tx};
use xfa::{Content, Form, Kind, Look, NodeId, Packets};

use crate::layout::PAD;
use crate::state::State;

/// Why the pages of a document in the form view can't change.
pub(crate) const PAGES_BLOCKED: &str = "Pages of a form in the form view can't change";
/// Why its comments can't.
pub(crate) const COMMENTS_BLOCKED: &str = "Can't add comments to a form in the form view";
/// Why its attached files can't.
pub(crate) const FILES_BLOCKED: &str = "Can't change attached files of a form in the form view";
/// Why it can't be printed.
pub(crate) const PRINT_BLOCKED: &str = "Print this form from Adobe Reader";
/// Why the view modes, the tools and page navigation are disabled.
pub(crate) const NO_PAGES: &str = "The form view has no pages";

/// The white margin around the form, in form points.
pub(crate) const SHEET_MARGIN: f32 = 24.0;

/// A dynamic form as the form view shows it.
pub(crate) struct FormView {
    pub(crate) form: Form,
    /// Each node's element key: `xfa:` and its path (`xfa:Form1.Trip[1].Place`; see
    /// [`keys`]).
    pub(crate) keys: HashMap<NodeId, String>,
    /// The images of the draws that show one, decoded: None for one that doesn't decode.
    pub(crate) images: HashMap<NodeId, Option<Pixels>>,
    /// How each node looks, read once from the template (the view is built often).
    looks: HashMap<NodeId, Look>,
}

impl FormView {
    /// The form `doc` shows in the form view: None unless it's a dynamic form whose template
    /// stays within the subset (an encrypted one too: it's read-only, as encrypted documents
    /// are).
    pub(crate) fn of(doc: &Document) -> Option<FormView> {
        let packets = doc.form_packets()?.ok()?;
        let form = Form::read(&Packets {
            template: packets.get("template").unwrap_or_default(),
            datasets: packets.get("datasets"),
            form: packets.get("form"),
            locale_set: packets.get("localeSet"),
        })
        .ok()?;
        let keys = keys(&form);
        let images = keys
            .keys()
            .filter(|&&id| form.node(id).kind == Kind::Draw)
            .filter_map(|&id| match form.content(id) {
                Content::Image(data) => Some((id, decode(&data))),
                _ => None,
            })
            .collect();
        let looks = keys.keys().map(|&id| (id, form.look(id))).collect();
        Some(FormView { form, keys, images, looks })
    }

    /// How node `id` looks.
    pub(crate) fn look(&self, id: NodeId) -> Cow<'_, Look> {
        match self.looks.get(&id) {
            Some(look) => Cow::Borrowed(look),
            None => Cow::Owned(self.form.look(id)),
        }
    }

    /// The width of the white sheet the form shows on, in form points.
    pub(crate) fn sheet_width(&self) -> f32 {
        self.form.width() + 2.0 * SHEET_MARGIN
    }
}

/// Image bytes (GIF, JPEG or PNG) as pixels; None if they don't decode.
fn decode(data: &[u8]) -> Option<Pixels> {
    let rgba = image::load_from_memory(data).ok()?.to_rgba8();
    let pixels = Pixels::new();
    pixels.set(rgba.width(), rgba.height(), rgba.into_raw());
    Some(pixels)
}

/// Every node's element key: `xfa:` and the path a script would name it by, names joined by dots
/// with `[n]` for the n-th (from 0, left out for the first) of a name, looking through unnamed
/// containers as [`Form::resolve`] does; an unnamed node gets its named ancestor's path and
/// `#` with a number.
fn keys(form: &Form) -> HashMap<NodeId, String> {
    let mut out = HashMap::new();
    let root = form.root();
    let path = form.node(root).name.clone().unwrap_or_default();
    out.insert(root, format!("xfa:{path}"));
    let (mut counts, mut unnamed) = (HashMap::new(), 0);
    walk(form, root, &path, &mut counts, &mut unnamed, &mut out);
    out
}

fn walk(
    form: &Form,
    id: NodeId,
    path: &str,
    counts: &mut HashMap<String, usize>,
    unnamed: &mut usize,
    out: &mut HashMap<NodeId, String>,
) {
    for &c in &form.node(id).children {
        match &form.node(c).name {
            Some(name) => {
                let base = format!("{path}.{name}");
                let n = counts.entry(base.clone()).or_insert(0);
                let key = if *n == 0 { base } else { format!("{base}[{n}]") };
                *n += 1;
                out.insert(c, format!("xfa:{key}"));
                walk(form, c, &key, counts, unnamed, out);
            }
            None => {
                *unnamed += 1;
                out.insert(c, format!("xfa:{path}#{unnamed}"));
                walk(form, c, path, counts, unnamed, out);
            }
        }
    }
}

impl State {
    /// Does the open document show in the form view?
    pub(crate) fn form_view(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.form.is_some())
    }

    /// The width the fits fit to the viewport, in document points: the widest page's, or the
    /// form view's sheet.
    pub(crate) fn fit_width(&self) -> Option<f32> {
        let doc = self.doc.as_ref()?;
        Some(doc.form.as_ref().map_or(doc.max_w, |f| f.sheet_width()))
    }

    /// The form view's zoom to `zoom`, keeping what's under viewport point `at` there.
    pub(crate) fn zoom_form(&mut self, zoom: f32, at: [f32; 2], tx: &mut Tx) {
        let Some(sheet) = self.doc.as_ref().and_then(|d| d.form.as_ref()).map(|f| f.sheet_width()) else {
            return;
        };
        let ratio = zoom / self.zoom;
        let vw = self.viewport[0];
        // The sheet is centered in content at least as wide as the viewport (`view::form`).
        let content = |z: f32| (sheet * z + 2.0 * PAD).max(vw);
        let left = |z: f32| (content(z) - sheet * z) / 2.0;
        let [sx, sy] = self.scroll.get();
        let x = (sx + at[0] - left(self.zoom)) * ratio + left(zoom) - at[0];
        let x = x.clamp(0.0, (content(zoom) - vw).max(0.0));
        let y = ((sy + at[1] - PAD) * ratio + PAD - at[1]).max(0.0);
        tx.scroll_to_instant("viewport", x, y);
        self.scroll.set([x, y]);
    }

    /// The form view's keys that move through it: up and down, a screen at a time, to the top
    /// and the end, with no modifier held. Returns whether `e` was one.
    pub(crate) fn form_key(&mut self, e: &rune::KeyEvent, tx: &mut Tx) -> bool {
        use rune::Key;
        let m = e.mods;
        if m.shift || m.cmd || m.alt || m.ctrl || m.logo {
            return false;
        }
        let key = &e.key;
        let page = self.viewport[1] * 0.9;
        match key {
            Key::Down => self.scroll_by(60.0, tx),
            Key::Up => self.scroll_by(-60.0, tx),
            Key::PageDown => self.scroll_by(page, tx),
            Key::PageUp => self.scroll_by(-page, tx),
            Key::Home => tx.scroll_to("viewport", self.scroll.get()[0], 0.0),
            Key::End => tx.scroll_to("viewport", self.scroll.get()[0], f32::MAX / 4.0),
            Key::Left | Key::Right => {
                let [sx, sy] = self.scroll.get();
                let dx = if *key == Key::Left { -60.0 } else { 60.0 };
                tx.scroll_to("viewport", (sx + dx).max(0.0), sy);
            }
            _ => return false,
        }
        true
    }
}
