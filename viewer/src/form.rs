//! The form view (see the glossary, ADR 0008): a dynamic form within the subset shows its
//! fields, text and sections in place of its pages (`view::form` draws it), and takes input.
//!
//! Its text, date, time and number fields are text inputs showing their values through their
//! pictures. Typing changes nothing until it's committed, as one edit: by leaving the field
//! (Tab, a press elsewhere), by Enter in a one-line field, and before anything that saves,
//! prints, closes or replaces the document. What's typed is stored through the field's picture
//! ([`Form::commit_text`]: a date as `YYYY-MM-DD`), and the field then shows the stored value
//! through its picture again. Esc throws the typing away. A comb field takes at most its
//! cells, a field with `maxChars` at most that many characters, and a number field only what a
//! number is written with and its pictures' literals as they show (`€` for a `$` in German; see
//! [`Form::limit_typed`]). A dropdown's choice, a checkbox's press and a radio button's are
//! edits at once, and so is a press on a button that has a script. Fields the template makes
//! read-only (`access`), buttons without scripts, image and signature fields, and every field of
//! a form that can't be filled in (an encrypted one whose permissions forbid it, one too damaged
//! to change) take no input.
//! Tab goes through the fields in the template's order.
//!
//! The form's scripts (run by [`Form`]) run when it opens and on each of these: a field entered
//! (`enter`) or left (`change` if it changed, `exit`), a choice made (`change`), a checkbox or
//! radio button pressed (`change`, `click`), a button pressed (`mouseDown`, `mouseUp`,
//! `click`), each followed by the calculations. What they do (values, sections shown or
//! hidden, instances added, removed or moved) is part of that one edit; an edit is made only
//! if something changed. Their messages (`app.alert`, `xfa.host.messageBox`) show in a dialog,
//! one after the other; Add file… they ask for (`app.execMenuItem("AddFileAttachment")`) opens
//! once they have run and their messages are closed (see `attach`).
//!
//! Each form edit ([`Edit::FillForm`]) holds the new datasets and form packets (the form state
//! with its checksum, [`Form::saved_packets`]), and the viewer keeps the form state it leaves;
//! undo and redo take the form view's model back to the state before or after it, without
//! merging the form again or running scripts.
//!
//! Required fields (`nullTest="error"`) carry a mark. A field's problem ([`Form::problems`]: a
//! required one empty, a value that doesn't fit its picture) is flagged in place once the field
//! has been left, and every problem is after a save or when a script calls
//! `xfa.form.execValidate`; a note above the form says how many are flagged, and after a save a
//! toast does. Saving is never blocked.
//!
//! A document in the form view can only have its form filled in and its attached files changed
//! (saved with the form's data in the same update): page edits and comments are blocked, saying
//! why, and so are printing (it would print the placeholder page), the view modes, the tools and
//! page navigation. Zoom works; Fit width fits the form.
//!
//! A dynamic form outside the subset, or one whose packets can't be read, shows a message in
//! place of its pages, saying in one line what it uses that the form view lacks
//! ([`unsupported_line`]). Its pages don't show either, so what's for the pages is blocked as
//! in the form view; its outline and attached files are there as usual.

use std::borrow::Cow;
use std::cell::Ref;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use pdfcore::{Damage, Document, Edit, FormPacketsError};
use rune::{Pixels, TextEdit, Tx};
use xfa::{
    Content, Control, Form, FormState, Header, Kind, Look, Message, Node, NodeId, Outcome, Packets, Problem, ReadError,
    RichText,
};

use crate::layout::PAD;
use crate::state::{Doc, State};

/// Why the view modes, the tools and page navigation are disabled, in the form view and for a
/// dynamic form that isn't supported.
pub(crate) const NO_PAGES: &str = "A dynamic form shows no pages";

/// The heading of the message a dynamic form that isn't supported shows.
pub(crate) const UNSUPPORTED_TITLE: &str = "This dynamic form isn't supported";
/// What the message suggests.
pub(crate) const UNSUPPORTED_HINT: &str = "Open it in Adobe Reader to fill it in.";

/// How many of what a form uses beyond the subset [`unsupported_line`] names.
const GAPS_NAMED: usize = 3;

/// What a required field's tooltip says.
pub(crate) const REQUIRED_HELP: &str = "Required";
/// What a flagged field's tooltip says when it's required and empty.
pub(crate) const MISSING_HELP: &str = "Required: this field is empty";
/// What a flagged field's tooltip says when its value doesn't fit.
pub(crate) const INVALID_HELP: &str = "This value doesn't fit the field";
/// What the note above the form adds after the flags' count: saving still works.
pub(crate) const FLAGS_SAVE: &str = "The form can still be saved.";

/// The white margin around the form, in form points.
pub(crate) const SHEET_MARGIN: f32 = 24.0;

/// What a draw shows, read once from the template (see [`Content`]), its image decoded.
pub(crate) enum Drawn {
    Text(RichText),
    /// None for one that doesn't decode.
    Image(Option<Image>),
    Line {
        rising: bool,
    },
    Nothing,
}

/// A dynamic form as the form view shows it. `view::form` builds the view often (each frame), so
/// what it reads from the template is read here once, when the form opens or changes.
pub(crate) struct FormView {
    form: Form,
    /// Each node's element key: `xfa:` and its path (`xfa:Form1.Trip[1].Place`; see
    /// [`keys`]).
    keys: HashMap<NodeId, String>,
    /// What each draw shows.
    draws: HashMap<NodeId, Drawn>,
    /// How each node looks.
    looks: HashMap<NodeId, Look>,
    /// The node ([`Form::uid`]) each id of `looks` and `draws` was read for: a node of an instance
    /// taken away and one added later may share an id.
    made_from: HashMap<NodeId, u64>,
    /// The first page area's content above its content area.
    header: Option<Header>,
    /// The width of the form's body, in form points.
    width: f32,
    /// The text inputs of the text, date, time and number fields that can take input (also
    /// those in hidden sections, which scripts may show), each showing its field's value through
    /// its picture or what's typed into it.
    texts: HashMap<NodeId, TextEdit>,
    /// The dropdown whose list is open.
    open_list: Option<NodeId>,
    /// Can the form be filled in (the document allows it and isn't too damaged to change, and a
    /// filled-in form can be saved)?
    fillable: bool,
    /// Does the document allow filling in a form that can't be saved without changing the
    /// catalog (see [`pdfcore::FormPackets::can_write`])? The form view says why it's read-only.
    catalog_bound: bool,
    /// The form state it opened with, which undoing every form edit takes it back to.
    opened: FormState,
    /// What's wrong with each field's value now (none on a form that can't be filled in).
    problems: HashMap<NodeId, Problem>,
    /// The fields left since the form opened, whose problems are flagged, by their uids
    /// ([`Form::uid`]): one taken away (with its instance, or by an undo) and brought back by
    /// an undo or redo is flagged again, and a new one that takes its id isn't.
    left: HashSet<u64>,
    /// Are all problems flagged (after a save, or a script's `execValidate`)?
    flag_all: bool,
}

impl FormView {
    /// The form `doc` shows in the form view, with any messages its opening scripts showed (what
    /// they asked for on open is left undone, as no reader asked for it): None unless it's a
    /// dynamic form, and for one whose template goes beyond the subset or whose packets can't be
    /// read, the line saying why it can't show ([`unsupported_line`]). An encrypted one within
    /// the subset shows, and can be filled in where its permissions (or the owner password that
    /// opened it) allow it.
    pub(crate) fn of(doc: &Document) -> Option<Result<(FormView, Vec<Message>), String>> {
        let packets = match doc.form_packets()? {
            Ok(packets) => packets,
            Err(e) => return Some(Err(unsupported_line(&Unsupported::Packets(e)))),
        };
        let read = Form::read(&Packets {
            template: packets.get("template").unwrap_or_default(),
            datasets: packets.get("datasets"),
            form: packets.get("form"),
            locale_set: packets.get("localeSet"),
        });
        let mut form = match read {
            Ok(form) => form,
            Err(e) => return Some(Err(unsupported_line(&Unsupported::Form(e)))),
        };
        let opening = form.open();
        let opened = form.state();
        let allowed = doc.restrictions().can_fill_forms();
        let saves = packets.can_write(&["datasets", "form"]);
        let width = form.width();
        let mut fv = FormView {
            form,
            keys: HashMap::new(),
            draws: HashMap::new(),
            looks: HashMap::new(),
            made_from: HashMap::new(),
            header: None,
            width,
            texts: HashMap::new(),
            open_list: None,
            fillable: allowed && saves && doc.damage() != Damage::Beyond,
            catalog_bound: allowed && !saves,
            opened,
            problems: HashMap::new(),
            left: HashSet::new(),
            flag_all: opening.validated,
        };
        fv.refresh();
        Some(Ok((fv, opening.messages)))
    }

    /// Takes in the nodes the form holds now (instances come and go, sections show and hide):
    /// their keys, looks, what draws show, the header and text inputs, each input showing its
    /// field's value.
    fn refresh(&mut self) {
        self.keys = keys(&self.form);
        let form = &self.form;
        let stale: Vec<NodeId> = self
            .made_from
            .iter()
            .filter(|&(id, &uid)| !self.keys.contains_key(id) || form.uid(*id) != uid)
            .map(|(&id, _)| id)
            .collect();
        for id in stale {
            self.made_from.remove(&id);
            self.looks.remove(&id);
            self.draws.remove(&id);
            // Another node now, or none: its input goes, and a typed field gets a new one.
            self.texts.remove(&id);
        }
        let new: Vec<NodeId> = self.keys.keys().copied().filter(|id| !self.made_from.contains_key(id)).collect();
        for id in new {
            self.made_from.insert(id, form.uid(id));
            self.looks.insert(id, form.look(id));
            if form.node(id).kind == Kind::Draw {
                let drawn = match form.content(id) {
                    Content::Text(t) => Drawn::Text(t),
                    Content::Image(data) => Drawn::Image(decode(&data)),
                    Content::Line { rising } => Drawn::Line { rising },
                    Content::None => Drawn::Nothing,
                };
                self.draws.insert(id, drawn);
            }
        }
        // Its items' presence can change.
        self.header = form.header();
        self.texts.retain(|id, _| self.keys.contains_key(id));
        let typed: Vec<NodeId> = self
            .keys
            .keys()
            .copied()
            .filter(|&id| self.fillable && !self.form.is_read_only(id) && self.is_typed(id))
            .collect();
        for id in typed {
            self.texts.entry(id).or_default();
        }
        self.sync_texts();
        self.problems = if self.fillable { self.form.problems().into_iter().collect() } else { HashMap::new() };
    }

    /// Can the form be filled in (see [`FormView::fillable`])? Only then are fields marked and
    /// flagged.
    pub(crate) fn fillable(&self) -> bool {
        self.fillable
    }

    /// Is field or exclusion group `id` marked as required (on a form that can be filled in)?
    pub(crate) fn required(&self, id: NodeId) -> bool {
        self.fillable && self.form.is_required(id) && self.form.takes_value(id)
    }

    /// The problem flagged on field or exclusion group `id`, if any: it has one, and it's been
    /// left or all are flagged.
    pub(crate) fn flag(&self, id: NodeId) -> Option<Problem> {
        self.problems.get(&id).copied().filter(|_| self.flag_all || self.left.contains(&self.form.uid(id)))
    }

    /// What the flags say, as a sentence: how many required fields are empty and how many
    /// values don't fit; None if nothing is flagged.
    pub(crate) fn flags_note(&self) -> Option<String> {
        let flags: Vec<Problem> = self.problems.keys().filter_map(|&id| self.flag(id)).collect();
        let missing = flags.iter().filter(|&&p| p == Problem::Missing).count();
        let invalid = flags.len() - missing;
        let empty = match missing {
            1 => "1 required field is empty".to_string(),
            n => format!("{n} required fields are empty"),
        };
        let unfit = match invalid {
            1 => "1 field has a value that doesn't fit".to_string(),
            n => format!("{n} fields have values that don't fit"),
        };
        match (missing, invalid) {
            (0, 0) => None,
            (_, 0) => Some(format!("{empty}.")),
            (0, _) => Some(format!("{unfit}.")),
            _ => Some(format!("{empty}, and {unfit}.")),
        }
    }

    /// Field or exclusion group `id` was left: its problem, if it has one, is flagged.
    fn leave(&mut self, id: NodeId) {
        if self.form.is_attached(id) {
            self.left.insert(self.form.uid(id));
        }
    }

    /// Flags every problem (after a save).
    pub(crate) fn flag_all(&mut self) {
        self.flag_all = true;
    }

    /// Does field `id` take input: the form can be filled in, the field shows, and the reader can
    /// give it a value ([`Form::takes_value`])?
    pub(crate) fn takes_input(&self, id: NodeId) -> bool {
        self.fillable && self.form.control(id).is_some() && self.form.takes_value(id) && self.form.is_visible(id)
    }

    /// Does button `id` take presses: the form can be filled in, the button is in it, not
    /// read-only, shows, and has a script to run?
    pub(crate) fn presses(&self, id: NodeId) -> bool {
        self.fillable
            && self.form.is_attached(id)
            && !self.form.is_read_only(id)
            && self.form.is_visible(id)
            && ["click", "mouseDown", "mouseUp"].iter().any(|a| self.form.has_event(id, a))
    }

    /// Is field `id` one that's typed into (text, date, time, number)?
    fn is_typed(&self, id: NodeId) -> bool {
        matches!(self.form.control(id), Some(Control::Text { .. } | Control::DateTime | Control::Numeric))
    }

    /// What field `id` shows (its input while nothing is typed): its value through its picture.
    pub(crate) fn shown(&self, id: NodeId) -> String {
        self.formatted(id).unwrap_or_default()
    }

    /// What field `id` shows for its value; None if it's null (a dropdown's item shown as
    /// nothing isn't).
    pub(crate) fn formatted(&self, id: NodeId) -> Option<String> {
        self.form.formatted_value(id)
    }

    /// Each text input takes its field's value again where it shows something else (an edit,
    /// undo or redo changed it), dropping any typing there.
    pub(crate) fn sync_texts(&mut self) {
        let ids: Vec<NodeId> = self.texts.keys().copied().collect();
        for id in ids {
            let shown = self.shown(id);
            let text = self.texts.get_mut(&id).unwrap();
            if text.text != shown {
                text.replace_text(shown);
            }
        }
    }

    /// Takes form state `state` (None: the one it opened with), its inputs showing its values.
    pub(crate) fn take_state(&mut self, state: Option<&FormState>) {
        self.form.restore(state.unwrap_or(&self.opened));
        self.open_list = None;
        self.refresh();
    }

    /// Field `id`'s typing cut to what it takes ([`Form::limit_typed`]). The caret keeps its
    /// place.
    fn limit_text(&mut self, id: NodeId) {
        if !self.form.is_attached(id) {
            return;
        }
        let Some(text) = self.texts.get_mut(&id) else { return };
        // Kept characters, each with its byte offset in the typing.
        let kept = self.form.limit_typed(id, &text.text);
        if kept.len() == text.text.chars().count() {
            return;
        }
        // Where an offset of the typing lands in what's kept.
        let moved = |offset: usize| kept.iter().take_while(|&&(at, _)| at < offset).map(|(_, c)| c.len_utf8()).sum();
        let (anchor, focus) = (moved(text.anchor), moved(text.focus));
        text.replace_text(kept.into_iter().map(|(_, c)| c).collect::<String>());
        text.anchor = anchor;
        text.focus = focus;
    }

    /// Field `id`'s input shows its value again, its typing dropped.
    fn revert_text(&mut self, id: NodeId) {
        if !self.form.is_attached(id) {
            return;
        }
        let shown = self.shown(id);
        if let Some(text) = self.texts.get_mut(&id).filter(|t| t.text != shown) {
            text.replace_text(shown);
        }
    }

    /// Is there typing in a field, not committed yet?
    pub(crate) fn has_typing(&self) -> bool {
        self.typing().next().is_some()
    }

    /// Each field with typing not committed yet, and that.
    fn typing(&self) -> impl Iterator<Item = (NodeId, &str)> {
        self.texts.iter().filter(|&(&id, t)| t.text != self.shown(id)).map(|(&id, t)| (id, t.text.as_str()))
    }

    /// No filling in from now on: the document turned out too damaged to change.
    pub(crate) fn make_read_only(&mut self) {
        self.fillable = false;
        self.open_list = None;
        self.texts.clear();
        self.refresh();
    }

    /// How node `id` looks.
    pub(crate) fn look(&self, id: NodeId) -> Cow<'_, Look> {
        match self.looks.get(&id) {
            Some(look) => Cow::Borrowed(look),
            None => Cow::Owned(self.form.look(id)),
        }
    }

    /// The width of the form's body, in form points.
    pub(crate) fn width(&self) -> f32 {
        self.width
    }

    /// The width of the white sheet the form shows on, in form points.
    pub(crate) fn sheet_width(&self) -> f32 {
        self.width + 2.0 * SHEET_MARGIN
    }

    /// The first page area's content above its content area, shown once above the form.
    pub(crate) fn header(&self) -> Option<&Header> {
        self.header.as_ref()
    }

    /// The root subform.
    pub(crate) fn root(&self) -> NodeId {
        self.form.root()
    }

    /// Node `id`: its kind, name, presence, and what it holds.
    pub(crate) fn node(&self, id: NodeId) -> Ref<'_, Node> {
        self.form.node(id)
    }

    /// Node `id`'s element key (see [`FormView::keys`]).
    pub(crate) fn key(&self, id: NodeId) -> &str {
        &self.keys[&id]
    }

    /// What draw `id` shows; None for a node that isn't one.
    pub(crate) fn drawn(&self, id: NodeId) -> Option<&Drawn> {
        self.draws.get(&id)
    }

    /// What field `id` takes its value with; None for other nodes.
    pub(crate) fn control(&self, id: NodeId) -> Option<Control> {
        self.form.control(id)
    }

    /// Does the template keep the reader from changing field `id` (see [`Form::is_read_only`])?
    pub(crate) fn is_read_only(&self, id: NodeId) -> bool {
        self.form.is_read_only(id)
    }

    /// Is checkbox or radio button `id` on?
    pub(crate) fn is_on(&self, id: NodeId) -> bool {
        self.form.is_on(id)
    }

    /// Dropdown `id`'s items, each as shown and as saved.
    pub(crate) fn items(&self, id: NodeId) -> Vec<(String, String)> {
        self.form.items(id)
    }

    /// The text input of typed field `id` (see [`FormView::texts`]), if it has one.
    pub(crate) fn text(&self, id: NodeId) -> Option<&TextEdit> {
        self.texts.get(&id)
    }

    /// The dropdown whose list is open.
    pub(crate) fn open_list(&self) -> Option<NodeId> {
        self.open_list
    }

    /// Is the form read-only only because saving it would change the catalog (see
    /// [`FormView::catalog_bound`])?
    pub(crate) fn catalog_bound(&self) -> bool {
        self.catalog_bound
    }
}

/// What tests read of the form view's model.
#[cfg(test)]
impl FormView {
    /// The node `path` names (see [`Form::resolve`]).
    pub(crate) fn at(&self, path: &str) -> NodeId {
        self.form.resolve(path).unwrap_or_else(|| panic!("no node {path}"))
    }

    /// What node `path` holds: None if it's null.
    pub(crate) fn value_at(&self, path: &str) -> Option<String> {
        self.form.value(self.at(path))
    }

    /// Was the form state applied when the form opened (its checksum matched)?
    pub(crate) fn state_applied(&self) -> bool {
        self.form.state_applied()
    }

    /// How many fields have a text input.
    pub(crate) fn inputs(&self) -> usize {
        self.texts.len()
    }
}

/// A draw's image at its own size and halved again and again, down to [`Image::SMALLEST`] pixels
/// on its long side: the GPU samples an image without mipmaps, so one drawn much smaller than its size
/// skips most of its pixels and looks grainy (the travel form's logo is 5000 px wide for 60 mm).
pub(crate) struct Image {
    /// Largest first.
    sizes: Vec<Pixels>,
}

impl Image {
    const SMALLEST: u32 = 32;

    /// The smallest size at least `width` pixels wide (the largest if none is).
    pub(crate) fn at_least(&self, width: f32) -> &Pixels {
        self.sizes.iter().rev().find(|p| p.size().0 as f32 >= width).unwrap_or(&self.sizes[0])
    }
}

/// Image bytes (GIF, JPEG or PNG) decoded; None if they don't decode.
fn decode(data: &[u8]) -> Option<Image> {
    use image::imageops::{FilterType, resize};
    let mut rgba = image::load_from_memory(data).ok()?.to_rgba8();
    let mut sizes = Vec::new();
    loop {
        let (w, h) = rgba.dimensions();
        let half = (w.max(h) > 2 * Image::SMALLEST && w.min(h) >= 2)
            .then(|| resize(&rgba, w.div_ceil(2), h.div_ceil(2), FilterType::Triangle));
        let pixels = Pixels::new();
        pixels.set(w, h, rgba.into_raw());
        sizes.push(pixels);
        match half {
            Some(next) => rgba = next,
            None => return Some(Image { sizes }),
        }
    }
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
    /// The form view of the open document, if it shows in one.
    pub(crate) fn form_view_ref(&self) -> Option<&FormView> {
        self.doc.as_ref().and_then(Doc::form)
    }

    /// [`State::form_view_ref`], to change.
    pub(crate) fn form_view_mut(&mut self) -> Option<&mut FormView> {
        self.doc.as_mut().and_then(Doc::form_mut)
    }

    /// The text input of form field `id` (see [`FormView::texts`]).
    pub(crate) fn form_text(&mut self, id: NodeId) -> &mut TextEdit {
        match self.doc.as_mut().and_then(Doc::form_mut).and_then(|f| f.texts.get_mut(&id)) {
            Some(text) => text,
            None => &mut self.stray_text,
        }
    }

    /// After typing into field `id`: no more than it takes (see [`FormView::limit_text`]).
    pub(crate) fn limit_form_text(&mut self, id: NodeId) {
        if let Some(fv) = self.form_view_mut() {
            fv.limit_text(id);
        }
    }

    /// Throws away the typing in field `id`: it shows its value again.
    pub(crate) fn revert_form_text(&mut self, id: NodeId) {
        if let Some(fv) = self.form_view_mut() {
            fv.revert_text(id);
        }
    }

    /// Leaves field `id`: commits its typing, if there is any, storing it through the field's
    /// picture (the field then shows the value stored), and runs its scripts (`change` if it
    /// changed, `exit`); one edit if anything changed. Its problem, if it has one, is flagged.
    pub(crate) fn commit_form_text(&mut self, id: NodeId, tx: &mut Tx) {
        let Some(fv) = self.form_view_mut().filter(|fv| fv.form.is_attached(id)) else { return };
        fv.leave(id);
        let typed = fv.texts.get(&id).filter(|t| t.text != fv.shown(id)).map(|t| t.text.clone());
        let made = match typed {
            Some(typed) => self.fill(move |form| form.commit_text(id, &typed), tx),
            None => self.fill(move |form| form.exit(id), tx),
        };
        // Typing that waits for the answer to "Repair file?" stays in its field meanwhile.
        if !made && !self.repair_prompt_shows() {
            self.revert_form_text(id);
        }
    }

    /// Enters field `id`: its `enter` scripts run (an edit if they changed anything).
    pub(crate) fn enter_form_field(&mut self, id: NodeId, tx: &mut Tx) {
        let Some(fv) = self.form_view_ref().filter(|fv| fv.form.is_attached(id)) else { return };
        if fv.form.has_event(id, "enter") {
            self.fill(move |form| form.enter(id), tx);
        }
    }

    /// Presses button `id`, as one edit after any typing's, if its scripts changed anything.
    pub(crate) fn press_form_button(&mut self, id: NodeId, tx: &mut Tx) {
        if self.typing_asks_to_repair(move |s, tx| s.press_form_button(id, tx)) {
            return;
        }
        self.commit_form_texts(tx);
        if self.form_view_ref().is_some_and(|fv| fv.presses(id)) {
            self.fill(move |form| form.press(id), tx);
        }
    }

    /// Closes the message a form's script showed; the next one, if any, shows.
    pub(crate) fn close_form_message(&mut self) {
        self.per_doc.form_effects.dismiss_message();
    }

    /// Commits the typing in every form field (see [`State::commit_form_text`]).
    pub(crate) fn commit_form_texts(&mut self, tx: &mut Tx) {
        let Some(fv) = self.form_view_ref() else { return };
        let mut typed: Vec<NodeId> = fv.typing().map(|(id, _)| id).collect();
        typed.sort();
        for id in typed {
            self.commit_form_text(id, tx);
        }
    }

    /// Commits any typing: the comment card's (see `comments`) and the form's. False while
    /// "Repair file?" shows, also if this makes it (see `repair`): what it was committed for (a
    /// save, closing) can't go ahead then, or the typing would be lost without a word.
    #[must_use]
    pub(crate) fn commit_typing(&mut self, tx: &mut Tx) -> bool {
        self.commit_card_text(tx);
        self.commit_form_texts(tx);
        !self.repair_prompt_shows()
    }

    /// Chooses the item of dropdown `id` saved as `saved`, as one edit after any typing's; the
    /// list closes.
    pub(crate) fn choose_form_item(&mut self, id: NodeId, saved: String, tx: &mut Tx) {
        let again = saved.clone();
        if self.typing_asks_to_repair(move |s, tx| s.choose_form_item(id, again, tx)) {
            return;
        }
        self.commit_form_texts(tx);
        if let Some(fv) = self.form_view_mut() {
            fv.open_list = None;
            fv.leave(id);
        }
        // An edit before may have removed it (`Form::choose` then does nothing).
        self.fill(move |form| form.choose(id, Some(saved.clone())), tx);
    }

    /// Opens dropdown `id`'s list, or closes it if it's open (see [`State::close_form_list`]).
    pub(crate) fn toggle_form_list(&mut self, id: NodeId) {
        match self.form_view_mut() {
            Some(fv) if fv.open_list == Some(id) => self.close_form_list(),
            Some(fv) => fv.open_list = Some(id),
            None => {}
        }
    }

    /// Closes the open dropdown list: the dropdown is left (its problem, if any, flagged).
    pub(crate) fn close_form_list(&mut self) {
        if let Some(fv) = self.form_view_mut()
            && let Some(id) = fv.open_list.take()
        {
            fv.leave(id);
        }
    }

    /// Toggles checkbox `id`, or turns radio button `id` on, as one edit after any typing's.
    pub(crate) fn press_form_check(&mut self, id: NodeId, tx: &mut Tx) {
        if self.typing_asks_to_repair(move |s, tx| s.press_form_check(id, tx)) {
            return;
        }
        self.commit_form_texts(tx);
        if let Some(fv) = self.form_view_mut().filter(|fv| fv.form.is_attached(id)) {
            // A radio button's problem is its group's.
            fv.leave(fv.form.exclusion_group(id).unwrap_or(id));
        }
        self.fill(move |form| form.toggle_check(id), tx);
    }

    /// Changes the form by `change` as one edit, if it changed anything; returns whether the edit
    /// was made. The scripts' messages and what they ask for queue in `form_effects`. On a form
    /// that can't be filled in nothing changes. In a document that has to be repaired first, the
    /// form goes back and `change` runs again after the repair, with what its scripts ask for.
    pub(crate) fn fill(&mut self, change: impl Fn(&mut Form) -> Outcome + 'static, tx: &mut Tx) -> bool {
        let Some(fv) = self.form_view_mut() else { return false };
        if !fv.fillable {
            return false;
        }
        let before = fv.form.state();
        let typing: Vec<(NodeId, String)> = fv.typing().map(|(id, text)| (id, text.to_string())).collect();
        let outcome = change(&mut fv.form);
        if outcome.changed && self.doc.as_ref().is_some_and(|d| d.damage != Damage::None) {
            if let Some(fv) = self.form_view_mut() {
                fv.take_state(Some(&before));
                // It stays until the question is answered.
                for (id, typed) in typing {
                    if let Some(text) = fv.texts.get_mut(&id) {
                        text.replace_text(typed);
                    }
                }
            }
            self.asks_to_repair(move |s, tx| {
                s.fill(change, tx);
            });
            return false;
        }
        let Some(fv) = self.form_view_mut() else { return false };
        if outcome.validated {
            fv.flag_all = true;
        }
        let made = outcome.changed && self.fill_edit(before, tx);
        // No requests after an edit that couldn't be made: the form went back.
        let requests = if made || !outcome.changed { outcome.requests } else { Vec::new() };
        self.per_doc.form_effects.enqueue(outcome.messages, requests);
        made
    }

    /// The form's change since `before` as one edit; if it can't be made, the form goes back.
    fn fill_edit(&mut self, before: FormState, tx: &mut Tx) -> bool {
        let Some(fv) = self.form_view_mut() else { return false };
        let saved = fv.form.saved_packets();
        let edit = Edit::FillForm { datasets: Arc::new(saved.datasets), form: Arc::new(saved.form) };
        let after = fv.form.state();
        if self.form_edit(edit, after, tx) {
            return true;
        }
        if let Some(fv) = self.form_view_mut() {
            fv.take_state(Some(&before));
        }
        false
    }

    /// Does the open document show in the form view?
    pub(crate) fn form_view(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.form().is_some())
    }

    /// Does the open document show no pages: it's in the form view, or a dynamic form that isn't
    /// supported? What's for the pages (the Pages tab, the tools, view modes, page navigation,
    /// selecting text, printing) is disabled then.
    pub(crate) fn no_pages(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| !d.shows_pages())
    }

    /// The width the fits fit to the viewport, in document points: the widest page's, or the
    /// form view's sheet.
    pub(crate) fn fit_width(&self) -> Option<f32> {
        let doc = self.doc.as_ref()?;
        Some(doc.form().map_or(doc.max_w, |f| f.sheet_width()))
    }

    /// The form view's zoom to `zoom`, keeping what's under viewport point `at` there.
    pub(crate) fn zoom_form(&mut self, zoom: f32, at: [f32; 2], tx: &mut Tx) {
        let Some(sheet) = self.form_view_ref().map(|f| f.sheet_width()) else {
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
        // The sheet's top, below the notes above it (whose height doesn't zoom).
        let top = PAD + self.form_above;
        let y = ((sy + at[1] - top) * ratio + top - at[1]).max(0.0);
        tx.scroll_to_instant("viewport", x, y);
        self.scroll.set([x, y]);
    }

    /// The form view's keys that move through it: up, down and sideways, a screen at a time, to
    /// the top and the end, with no modifier held. Returns whether `e` was one.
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

/// Why a dynamic form can't show in the form view.
enum Unsupported {
    /// Its packets can't be read.
    Packets(FormPacketsError),
    /// Its template goes beyond the subset, or a packet isn't well-formed.
    Form(ReadError),
}

/// The line the message of a dynamic form that isn't supported says why with: what it uses
/// beyond the subset, the first few named ("It uses barcode fields and password fields."),
/// or what's wrong with its packets.
fn unsupported_line(why: &Unsupported) -> String {
    match why {
        Unsupported::Packets(FormPacketsError::Missing) => "Its form packets are missing.".into(),
        Unsupported::Packets(FormPacketsError::NotAnArray) => "It stores its form as one packet.".into(),
        Unsupported::Packets(FormPacketsError::Damaged) => "Its form packets are damaged.".into(),
        Unsupported::Form(ReadError::Unreadable(packet)) => format!("Its {packet} packet can't be read."),
        Unsupported::Form(ReadError::Unsupported(gaps)) => {
            let named = &gaps[..gaps.len().min(GAPS_NAMED)];
            let more = gaps.len() - named.len();
            let list = match (named, more) {
                ([], _) => return "It uses what the form view doesn't support.".into(),
                ([only], 0) => only.clone(),
                ([init @ .., last], 0) => format!("{} and {last}", init.join(", ")),
                (named, more) => format!("{} and {more} more", named.join(", ")),
            };
            format!("It uses {list}.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_is_kept_halved_and_drawn_from_the_smallest_size_that_is_wide_enough() {
        let mut png = Vec::new();
        image::RgbaImage::new(300, 100).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let image = decode(&png).unwrap();
        let widths: Vec<u32> = image.sizes.iter().map(|p| p.size().0).collect();
        assert_eq!(widths, [300, 150, 75, 38], "halved while the long side stays over 32 px");
        assert_eq!(image.at_least(100.0).size(), (150, 50));
        assert_eq!(image.at_least(75.0).size(), (75, 25));
        assert_eq!(image.at_least(10.0).size(), (38, 13), "the smallest");
        assert_eq!(image.at_least(1000.0).size(), (300, 100), "the largest at most");
    }

    fn gaps(gaps: &[&str]) -> String {
        unsupported_line(&Unsupported::Form(ReadError::Unsupported(gaps.iter().map(|g| g.to_string()).collect())))
    }

    #[test]
    fn the_line_names_the_first_three_gaps() {
        assert_eq!(gaps(&["barcode fields"]), "It uses barcode fields.");
        assert_eq!(gaps(&["barcode fields", "drawn shapes"]), "It uses barcode fields and drawn shapes.");
        assert_eq!(
            gaps(&["linked fragments", "custom validation messages", "FormCalc scripts"]),
            "It uses linked fragments, custom validation messages and FormCalc scripts."
        );
        assert_eq!(
            gaps(&["page break content", "drawn shapes", "barcode fields", "submitting the form", "data connections"]),
            "It uses page break content, drawn shapes, barcode fields and 2 more."
        );
    }

    #[test]
    fn the_line_says_which_packet_cant_be_read() {
        assert_eq!(
            unsupported_line(&Unsupported::Form(ReadError::Unreadable("datasets"))),
            "Its datasets packet can't be read."
        );
        assert_eq!(
            unsupported_line(&Unsupported::Packets(FormPacketsError::NotAnArray)),
            "It stores its form as one packet."
        );
        assert_eq!(unsupported_line(&Unsupported::Packets(FormPacketsError::Damaged)), "Its form packets are damaged.");
    }
}
