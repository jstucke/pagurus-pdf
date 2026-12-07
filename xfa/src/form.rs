//! The merged form (ADR 0008): the template's containers bound to the data, as
//! Reader merges them, then the form state applied if its checksum matches.
//!
//! Binding, for the subset:
//! - a named subform binds to the first unbound data group of its name in its parent's data
//!   (default binding, `once`), and is the data scope of what it holds; an unnamed one, or one
//!   with `match="none"`, is transparent: what it holds binds in its parent's scope;
//! - a field (or exclusion group) binds to the first unbound data value of its name in its
//!   scope; `global` to a value of its name in its scope, else anywhere in the data (shared by
//!   every field that binds so); `none` leaves it unbound; `dataRef` (`$.A.B`) to the value or
//!   group that path names from its scope;
//! - what binds but finds no data gets new data, as Reader adds it: a group, or a value holding
//!   the field's default;
//! - a repeating subform (`occur`) gets one instance per data group of its name, within `min`
//!   and `max`, and `initial` instances when the data has none. A transparent repeating
//!   subform (table rows whose fields lie flat in the parent's data) gets instances while the
//!   next one would take some data.
//!
//! The page set binds last, so the fields on its pages (mostly `global`) don't take data meant
//! for the body.

use std::cell::{Ref, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use crate::checksum::TemplateDigest;
use crate::look::{Content, Control, Header, Look};
use crate::picture::{Category, Locale};
use crate::scripts::{self, Outcome, Runtime, TIME_LIMIT};
use crate::xml::{Xml, XmlId, escape};

/// A number picture that fits any number a reader types (up to 19 digits before the point and
/// 10 after it), for a number field without a picture.
const ANY_NUMBER: &str = "zzzzzzzzzzzzzzzzzz9.zzzzzzzzzz";

/// The namespace of the data packet's own elements and attributes (`xfa:data`,
/// `xfa:dataNode`).
pub const DATA_NAMESPACE: &str = "http://www.xfa.org/schema/xfa-data/1.0/";

/// The form packet's namespace, as Reader writes it, for a form that has no form packet yet.
const FORM_NAMESPACE: &str = "http://www.xfa.org/schema/xfa-form/2.8/";

/// A node of the merged form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(usize);

/// What a node of the merged form is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A section: it holds other nodes, and may repeat.
    Subform,
    Field,
    /// A group of fields of which one is on (radio buttons).
    ExclGroup,
    Draw,
    PageSet,
    PageArea,
}

impl Kind {
    fn of(element: &str) -> Option<Kind> {
        Some(match element {
            "subform" => Kind::Subform,
            "field" => Kind::Field,
            "exclGroup" => Kind::ExclGroup,
            "draw" => Kind::Draw,
            "pageSet" => Kind::PageSet,
            "pageArea" => Kind::PageArea,
            _ => return None,
        })
    }

    /// The element name, as in the template and the form packet.
    pub fn element(self) -> &'static str {
        match self {
            Kind::Subform => "subform",
            Kind::Field => "field",
            Kind::ExclGroup => "exclGroup",
            Kind::Draw => "draw",
            Kind::PageSet => "pageSet",
            Kind::PageArea => "pageArea",
        }
    }
}

/// Whether a node shows, and whether it takes room when it doesn't.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Visible,
    /// Not shown, but takes its room.
    Invisible,
    /// Not shown, and takes no room.
    Hidden,
    /// Hidden, and its events and calculations don't run.
    Inactive,
}

impl Presence {
    pub(crate) fn parse(value: Option<&str>) -> Presence {
        match value {
            Some("invisible") => Presence::Invisible,
            Some("hidden") => Presence::Hidden,
            Some("inactive") => Presence::Inactive,
            _ => Presence::Visible,
        }
    }

    /// Does it take part in the layout: shown, or invisible but taking its room?
    pub fn takes_room(self) -> bool {
        matches!(self, Presence::Visible | Presence::Invisible)
    }

    /// The `presence` value, as the template and the form packet write it.
    pub fn as_str(self) -> &'static str {
        match self {
            Presence::Visible => "visible",
            Presence::Invisible => "invisible",
            Presence::Hidden => "hidden",
            Presence::Inactive => "inactive",
        }
    }
}

/// Where a node's value lives.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    /// Not a node with a value (a subform, a draw…).
    None,
    /// In the data: the value element it's bound to.
    Data(XmlId),
    /// In the node itself (unbound fields; their value is saved in the form state).
    Own(Option<String>),
}

#[derive(Debug, Clone)]
pub struct Node {
    pub kind: Kind,
    /// None for an unnamed node (unnamed subforms are transparent to the data and to paths).
    pub name: Option<String>,
    pub presence: Presence,
    /// None for the root.
    pub parent: Option<NodeId>,
    /// In the template's order, each instance of a repeating subform in its place.
    pub children: Vec<NodeId>,
    /// The template element it's made from (instances of a repeating subform share it).
    pub template: XmlId,
    /// For a subform, the data group its children bind in.
    scope: XmlId,
    value: Value,
    /// Whether a value is required: the `validate`'s `nullTest` (`disabled`, `warning` or
    /// `error`), as scripts may change it.
    mandatory: String,
    /// Tells this node from every other the form has made, also one with its id: ids index the
    /// nodes, which a [`Form::restore`] takes back, so a node made after it may reuse one.
    uid: u64,
}

/// What's wrong with a field's value, for the form view to flag (see [`Form::problems`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// It's required (`nullTest="error"`) and has no value.
    Missing,
    /// Its value doesn't fit its picture, or isn't the date, time or number it should be.
    Invalid,
}

/// The packets a form is read from (decoded stream bytes).
#[derive(Debug, Clone, Copy, Default)]
pub struct Packets<'a> {
    pub template: &'a [u8],
    pub datasets: Option<&'a [u8]>,
    pub form: Option<&'a [u8]>,
    /// The locales the form's pictures use (month names, number symbols).
    pub locale_set: Option<&'a [u8]>,
}

/// Why a form can't show in the form view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// The packet named isn't well-formed XML.
    Unreadable(&'static str),
    /// The template uses what the form view doesn't support, as short descriptions ("barcode
    /// fields").
    Unsupported(Vec<String>),
}

/// A dynamic form: its merged model, state and scripts (ADR 0008).
///
/// [`Form::read`] merges the packets without running scripts (for inspection). [`Form::open`]
/// and the interaction methods (`enter`, `commit_text`, `exit`, `choose`, `check`, `press`) run
/// the form's scripts and return an [`Outcome`].
pub struct Form {
    model: Rc<RefCell<Model>>,
    scripts: Option<Runtime>,
    limit: Duration,
}

impl Form {
    /// The form in `packets`: the template checked against the subset, merged with the data,
    /// and the form state applied if its checksum matches the template and data. No scripts run
    /// until [`Form::open`] or an interaction is called.
    pub fn read(packets: &Packets<'_>) -> Result<Form, ReadError> {
        let model = Model::read(packets)?;
        Ok(Form { model: Rc::new(RefCell::new(model)), scripts: None, limit: TIME_LIMIT })
    }

    /// Sets the time limit per script run.
    pub fn time_limit(mut self, limit: Duration) -> Form {
        self.limit = limit;
        if let Some(scripts) = &mut self.scripts {
            scripts.set_time_limit(limit);
        }
        self
    }

    fn runtime(&mut self) -> &mut Runtime {
        self.scripts.get_or_insert_with(|| Runtime::new(self.model.clone(), self.limit))
    }

    fn interact(&mut self, id: NodeId, f: impl FnOnce(&mut Runtime)) -> Outcome {
        if !self.is_attached(id) {
            return Outcome::default();
        }
        self.runtime().collect(f)
    }

    /// Runs the form's opening scripts (`initialize`, calculations, `docReady`), defining script
    /// objects first if needed.
    pub fn open(&mut self) -> Outcome {
        self.runtime().open()
    }

    /// Dropdown `id`'s item saved as `saved` chosen (None: emptied): its `change` (if it's
    /// another), the value, and the calculations.
    pub fn choose(&mut self, id: NodeId, saved: Option<String>) -> Outcome {
        self.interact(id, |s| s.choose(id, saved))
    }

    /// Typed field `id` left with `typed`: parsed through its pictures, stored, its `change`
    /// if it changed, its `exit`, and the calculations.
    pub fn commit_text(&mut self, id: NodeId, typed: &str) -> Outcome {
        self.interact(id, |s| s.commit_text(id, typed))
    }

    /// Field `id` left without changing its text: its `exit`, and the calculations.
    pub fn exit(&mut self, id: NodeId) -> Outcome {
        self.interact(id, |s| s.exit(id))
    }

    /// Checkbox `id` turned on or off, or radio button `id` on: the value, its `change` (and its
    /// group's) if it changed, its `click`, and the calculations.
    pub fn check(&mut self, id: NodeId, on: bool) -> Outcome {
        self.interact(id, |s| s.check(id, on))
    }

    /// Toggles checkbox `id`, or turns radio button `id` on: the value, its `change` (and its
    /// group's) if it changed, its `click`, and the calculations.
    pub fn toggle_check(&mut self, id: NodeId) -> Outcome {
        if !self.is_attached(id) {
            return Outcome::default();
        }
        let on = !self.is_on(id);
        self.runtime().collect(|s| s.check(id, on))
    }

    /// Button `id` pressed: its `mouseDown`, `mouseUp` and `click`, and the calculations.
    pub fn press(&mut self, id: NodeId) -> Outcome {
        self.interact(id, |s| s.press(id))
    }

    /// Field `id` entered: its `enter`, and the calculations.
    pub fn enter(&mut self, id: NodeId) -> Outcome {
        self.interact(id, |s| s.enter(id))
    }

    /// Does node `id` have a script for `activity` (`click`…)?
    pub fn has_event(&self, id: NodeId, activity: &str) -> bool {
        scripts::has_event(&self.model.borrow(), id, activity)
    }

    /// The root subform.
    pub fn root(&self) -> NodeId {
        self.model.borrow().root()
    }

    pub fn node(&self, id: NodeId) -> Ref<'_, Node> {
        Ref::map(self.model.borrow(), |m| m.node(id))
    }

    /// Was the form state applied (its checksum matched)?
    pub fn state_applied(&self) -> bool {
        self.model.borrow().state_applied()
    }

    /// The value of field or exclusion group `id`: None if it's null (empty) or has none.
    pub fn value(&self, id: NodeId) -> Option<String> {
        self.model.borrow().value(id)
    }

    /// What field `id` shows for its value: through its display picture (`<format><picture>`),
    /// or the display item of a list's saved one; None if it's null. A value its picture
    /// doesn't fit shows as it is.
    pub fn formatted_value(&self, id: NodeId) -> Option<String> {
        self.model.borrow().formatted_value(id)
    }

    /// Field `id`'s items (a list's choices, a checkbox's on and off values), each as shown and
    /// as saved: from its `<items>`, the saved ones from the list with `save="1"` where there
    /// are two.
    pub fn items(&self, id: NodeId) -> Vec<(String, String)> {
        self.model.borrow().items(id)
    }

    /// What the form holds now (its data, values, sections and their presence), to come back
    /// to with [`Form::restore`].
    pub fn state(&self) -> FormState {
        self.model.borrow().state()
    }

    /// Makes the form hold what it held when `state` was taken (of this form).
    pub fn restore(&mut self, state: &FormState) {
        self.model.borrow_mut().restore(state);
    }

    /// The packets that save the form as it is now: its data, and its form state with its
    /// checksum.
    pub fn saved_packets(&self) -> SavedPackets {
        self.model.borrow().saved_packets()
    }

    /// Does the template keep the reader from changing field `id`: its `access`, or a
    /// container's, is `readOnly`, `protected` or `nonInteractive`?
    pub fn is_read_only(&self, id: NodeId) -> bool {
        self.model.borrow().is_read_only(id)
    }

    /// The characters of `typed`, typing into field `id`, that it takes, each with its byte
    /// offset in `typed`: at most its comb's cells (or, without a display picture whose literals
    /// would count, its `maxChars`), and in a number field only what numbers are written with and
    /// its pictures' literals as they show (`€` for a `$` in German), not their syntax.
    pub fn limit_typed(&self, id: NodeId, typed: &str) -> Vec<(usize, char)> {
        self.model.borrow().limit_typed(id, typed)
    }

    /// Does node `id` show: it and every container of it visible (not invisible, which takes its
    /// room unseen, nor hidden)?
    pub fn is_visible(&self, id: NodeId) -> bool {
        self.model.borrow().is_visible(id)
    }

    /// Node `id`'s uid: unlike its id, never another node's, whatever was undone (restored).
    pub fn uid(&self, id: NodeId) -> u64 {
        self.model.borrow().uid(id)
    }

    /// Is `id` bound to data (its value is saved in the data, not the form state)?
    pub fn is_bound(&self, id: NodeId) -> bool {
        self.model.borrow().is_bound(id)
    }

    /// The node `path` names from the root: names joined by dots, each with an optional `[n]`
    /// for the n-th (from 0) of that name; the root subform's name comes first. Unnamed
    /// subforms are looked through, as in Reader's scripts.
    pub fn resolve(&self, path: &str) -> Option<NodeId> {
        self.model.borrow().resolve(path)
    }

    /// Is `id` a node of the form as it is now: in its tree (not removed with an instance, nor
    /// made by an edit that a [`Form::restore`] undid)?
    pub fn is_attached(&self, id: NodeId) -> bool {
        self.model.borrow().is_attached(id)
    }

    /// Can the reader give field or exclusion group `id` a value: the template doesn't make it
    /// read-only, and its control takes one (not a button, image or signature field)?
    pub fn takes_value(&self, id: NodeId) -> bool {
        self.model.borrow().takes_value(id)
    }

    /// The exclusion group radio button `id` is in, if it's one.
    pub fn exclusion_group(&self, id: NodeId) -> Option<NodeId> {
        self.model.borrow().exclusion_group(id)
    }

    /// Does node `id` require a value: is its `nullTest` (or what a script set) `error`?
    /// A radio button's requirement is its group's: it's never required itself.
    pub fn is_required(&self, id: NodeId) -> bool {
        self.model.borrow().is_required(id)
    }

    /// What's wrong with the value of each field and exclusion group the reader can change (it
    /// shows, and [`Form::takes_value`]), in the template's order.
    pub fn problems(&self) -> Vec<(NodeId, Problem)> {
        self.model.borrow().problems()
    }

    /// How node `id` shows.
    pub fn look(&self, id: NodeId) -> Look {
        self.model.borrow().look(id)
    }

    /// What field `id` takes its value with; None for other nodes.
    pub fn control(&self, id: NodeId) -> Option<Control> {
        self.model.borrow().control(id)
    }

    /// Is checkbox or radio button `id` on: its value (or, in a group, the group's) is its first
    /// item, `1` if it has none?
    pub fn is_on(&self, id: NodeId) -> bool {
        self.model.borrow().is_on(id)
    }

    /// What draw `id` shows (a field's own value is [`Form::formatted_value`]).
    pub fn content(&self, id: NodeId) -> Content {
        self.model.borrow().content(id)
    }

    /// The width of the form's body: its first page area's content area, else its root
    /// subform's, else A4's less margins.
    pub fn width(&self) -> f32 {
        self.model.borrow().width()
    }

    /// The first page area's content above its content area; None if it has none.
    pub fn header(&self) -> Option<Header> {
        self.model.borrow().header()
    }
}

/// The merged form model inside [`Form`]: its nodes, its template and its data.
#[derive(Debug, Clone)]
pub(crate) struct Model {
    template: Xml,
    data: Xml,
    /// The `xfa:data` element.
    data_root: XmlId,
    nodes: Vec<Node>,
    root: NodeId,
    /// Data elements bound once already.
    bound: HashSet<XmlId>,
    /// Data groups the merge added (empty ones would look like values).
    added_groups: HashSet<XmlId>,
    state_applied: bool,
    /// N(template) hashed, for the checksum of the form packet saved.
    digest: TemplateDigest,
    /// The namespace of the form packet the form was read with, the one saved goes in.
    state_namespace: String,
    /// The locale the form's pictures format in.
    locale: Locale,
    /// Counts the changes to values, presence and instances, to tell whether something (a
    /// script) changed the form.
    revision: u64,
    /// The uid of the next node made ([`Model::uid`]); a restore doesn't take it back.
    next_uid: u64,
}

impl Model {
    /// The form in `packets`: the template checked against the subset, merged with the data,
    /// and the form state applied if its checksum matches the template and data.
    pub(crate) fn read(packets: &Packets<'_>) -> Result<Model, ReadError> {
        let template = Xml::parse(packets.template).ok_or(ReadError::Unreadable("template"))?;
        let gaps = crate::subset::gaps(&template);
        if !gaps.is_empty() {
            return Err(ReadError::Unsupported(gaps));
        }
        let data = match packets.datasets {
            Some(bytes) => Some(Xml::parse(bytes).ok_or(ReadError::Unreadable("datasets"))?),
            None => None,
        };
        let locales = match packets.locale_set {
            Some(bytes) => Some(Xml::parse(bytes).ok_or(ReadError::Unreadable("localeSet"))?),
            None => None,
        };
        let state = match packets.form {
            Some(bytes) => Some(Xml::parse(bytes).ok_or(ReadError::Unreadable("form"))?),
            None => None,
        };
        let mut form = Model::merge(template, data);
        if let Some(locales) = &locales {
            let root = form.template.child(form.template.root(), "subform");
            let name = root.and_then(|r| form.template.attr(r, "locale"));
            form.locale = Locale::read(locales, name);
        }
        form.digest = TemplateDigest::new(packets.template);
        if let Some(state) = state {
            if let Some(namespace) = state.get(state.root()).namespace.as_deref().filter(|n| !n.is_empty()) {
                form.state_namespace = namespace.into();
            }
            let stored = state.attr(state.root(), "checksum");
            if stored.is_some_and(|s| s == form.digest.checksum(packets.datasets.unwrap_or_default())) {
                form.apply_state(&state);
                form.state_applied = true;
            }
        }
        Ok(form)
    }

    /// The root subform.
    pub(crate) fn root(&self) -> NodeId {
        self.root
    }

    pub(crate) fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0]
    }

    /// The template the form is made from.
    pub(crate) fn template(&self) -> &Xml {
        &self.template
    }

    /// The data, with what the merge added (the `xfa:datasets` packet's tree).
    #[cfg(test)]
    pub(crate) fn data(&self) -> &Xml {
        &self.data
    }

    /// Was the form state applied (its checksum matched)?
    pub(crate) fn state_applied(&self) -> bool {
        self.state_applied
    }

    /// The value of field or exclusion group `id`: None if it's null (empty) or has none.
    pub(crate) fn value(&self, id: NodeId) -> Option<String> {
        match &self.nodes[id.0].value {
            Value::None => None,
            Value::Data(d) => Some(self.data.text(*d)).filter(|t| !t.is_empty()),
            Value::Own(v) => v.clone(),
        }
    }

    /// What field `id` shows for its value: through its display picture (`<format><picture>`),
    /// or the display item of a list's saved one; None if it's null. A value its picture
    /// doesn't fit shows as it is.
    pub(crate) fn formatted_value(&self, id: NodeId) -> Option<String> {
        let value = self.value(id)?;
        let t = self.nodes[id.0].template;
        if self.ui(t) == Some("choiceList") {
            let items = self.items(id);
            return Some(items.into_iter().find(|(_, save)| *save == value).map_or(value, |(display, _)| display));
        }
        if let Some(picture) = self.picture(t, "format") {
            return Some(crate::picture::format(&picture, &value, self.category(t), &self.locale).unwrap_or(value));
        }
        Some(value)
    }

    /// What field `id` stores for text `typed`, read back through its edit picture
    /// (`<ui><picture>`), then its display picture: a date as `YYYY-MM-DD` (also typed so), a
    /// time as `HH:MM`, a number as its digits with a point; a list's displayed item as its
    /// saved one. Typing that fits no picture is stored as typed, but for spaces around it;
    /// None for nothing typed.
    pub(crate) fn input_value(&self, id: NodeId, typed: &str) -> Option<String> {
        let untrimmed = typed;
        let typed = typed.trim();
        if typed.is_empty() {
            return None;
        }
        let t = self.nodes[id.0].template;
        if self.ui(t) == Some("choiceList") {
            let items = self.items(id);
            // As typed first: an item may end in a space.
            let found = items
                .iter()
                .find(|(display, _)| display == untrimmed)
                .or_else(|| items.iter().find(|(display, _)| display == typed));
            return Some(found.map_or_else(|| typed.into(), |(_, save)| save.clone()));
        }
        let category = self.category(t);
        let parsed = [self.picture(t, "ui"), self.picture(t, "format")]
            .into_iter()
            .flatten()
            .find_map(|p| crate::picture::parse(&p, typed, category, &self.locale));
        if let Some(parsed) = parsed {
            return Some(parsed);
        }
        let fallback = match category {
            Category::Date => crate::picture::parse("YYYY-MM-DD", typed, Category::Date, &self.locale),
            Category::Time => crate::picture::parse("HH:MM", typed, Category::Time, &self.locale),
            Category::Num => crate::picture::parse(ANY_NUMBER, typed, Category::Num, &self.locale),
            Category::Text => None,
        };
        Some(fallback.unwrap_or_else(|| typed.into()))
    }

    /// Field `id`'s items (a list's choices, a checkbox's on and off values), each as shown and
    /// as saved: from its `<items>`, the saved ones from the list with `save="1"` where there
    /// are two.
    pub(crate) fn items(&self, id: NodeId) -> Vec<(String, String)> {
        let t = self.nodes[id.0].template;
        let lists: Vec<XmlId> = self.template.children(t).filter(|&c| self.template.name(c) == "items").collect();
        let texts = |l: XmlId| self.template.children(l).map(|c| self.template.text(c)).collect::<Vec<_>>();
        let saved = lists.iter().copied().find(|&l| self.template.attr(l, "save") == Some("1"));
        let shown = lists.iter().copied().find(|&l| Some(l) != saved).or(saved);
        let Some(shown) = shown else { return Vec::new() };
        let shown = texts(shown);
        let saved = saved.map_or_else(|| shown.clone(), texts);
        shown.into_iter().zip(saved).collect()
    }

    /// The saved value checkbox or radio button `id` stands for when on (`1` if it has no items).
    fn on_value(&self, id: NodeId) -> String {
        self.items(id).into_iter().next().map_or_else(|| "1".into(), |(_, s)| s)
    }

    /// The saved value checkbox `id` stands for when off (`0` if it has fewer than two items).
    fn off_value(&self, id: NodeId) -> String {
        self.items(id).into_iter().nth(1).map_or_else(|| "0".into(), |(_, s)| s)
    }

    /// The exclusion group radio button `id` is in, with the value it stands for there.
    fn radio(&self, id: NodeId) -> Option<(NodeId, String)> {
        Some((self.exclusion_group(id)?, self.on_value(id)))
    }

    /// Is checkbox or radio button `id` on: its value (or, in a group, the group's) is its on
    /// value?
    pub(crate) fn is_on(&self, id: NodeId) -> bool {
        match self.radio(id) {
            Some((group, on)) => self.value(group).is_some_and(|v| v == on),
            None => self.value(id).is_some_and(|v| v == self.on_value(id)),
        }
    }

    /// Node `id`'s value as scripts see it: a radio button's is its group's when that's the one
    /// it stands for, else null.
    pub(crate) fn raw_value(&self, id: NodeId) -> Option<String> {
        match self.radio(id) {
            Some((group, on)) => self.value(group).filter(|v| *v == on),
            None => self.value(id),
        }
    }

    /// What node `id` shows for its value, a radio button's as [`Model::raw_value`].
    pub(crate) fn shown(&self, id: NodeId) -> Option<String> {
        match self.radio(id) {
            Some((group, on)) => self.value(group).filter(|v| *v == on),
            None => self.formatted_value(id),
        }
    }

    /// Sets node `id`'s value as a script does: a radio button's sets its group's to the value
    /// it stands for (if it's that), or empties it (if it was).
    pub(crate) fn set_raw_value(&mut self, id: NodeId, value: Option<String>) -> bool {
        match self.radio(id) {
            Some((group, on)) if value.as_deref() == Some(on.as_str()) => self.set_value(group, value),
            Some((group, on)) if self.value(group).as_deref() == Some(on.as_str()) => self.set_value(group, None),
            Some(_) => false,
            None => self.set_value(id, value),
        }
    }

    /// The name of field `t`'s control (`textEdit`, `choiceList`…), if it says.
    fn ui(&self, t: XmlId) -> Option<&str> {
        let ui = self.template.child(t, "ui")?;
        self.template.children(ui).map(|c| self.template.name(c)).find(|n| *n != "picture")
    }

    /// What field `t`'s value is, as its `<value>` element says, else as its control does (a
    /// number field holds a number, a date field a date).
    fn category(&self, t: XmlId) -> Category {
        let kind = self.template.child(t, "value").and_then(|v| self.template.children(v).next());
        match kind.map(|k| self.template.name(k)) {
            Some("date" | "dateTime") => Category::Date,
            Some("time") => Category::Time,
            Some("integer" | "decimal" | "float") => Category::Num,
            Some(_) => Category::Text,
            None => match self.ui(t) {
                Some("numericEdit") => Category::Num,
                Some("dateTimeEdit") => Category::Date,
                _ => Category::Text,
            },
        }
    }

    /// Sets the value of field or exclusion group `id` (None: null), in the data it's bound to
    /// (so every field bound to the same data shows it) or in itself. Returns whether it
    /// changed.
    pub(crate) fn set_value(&mut self, id: NodeId, value: Option<String>) -> bool {
        if self.value(id) == value.clone().filter(|v| !v.is_empty()) {
            return false;
        }
        match &mut self.nodes[id.0].value {
            Value::None => return false,
            &mut Value::Data(d) => self.data.set_text(d, value.as_deref().unwrap_or_default()),
            Value::Own(own) => *own = value.filter(|v| !v.is_empty()),
        }
        self.revision += 1;
        true
    }

    /// Turns checkbox or radio button `id` on or off: a checkbox takes its first item's value
    /// or its second's (`1` and `0` if it has none); a radio button turned on gives its group
    /// its value, and turns off only by another being turned on. Returns whether it changed.
    pub(crate) fn check(&mut self, id: NodeId, on: bool) -> bool {
        match self.radio(id) {
            Some((group, on_value)) => on && self.set_value(group, Some(on_value)),
            None => self.set_value(id, Some(if on { self.on_value(id) } else { self.off_value(id) })),
        }
    }

    /// What the form holds now (its data, values, sections and their presence), to come back
    /// to with [`Model::restore`].
    pub(crate) fn state(&self) -> FormState {
        FormState {
            data: self.data.clone(),
            nodes: self.nodes.clone(),
            root: self.root,
            bound: self.bound.clone(),
            added_groups: self.added_groups.clone(),
        }
    }

    /// Makes the form hold what it held when `state` was taken (of this form).
    pub(crate) fn restore(&mut self, state: &FormState) {
        self.data = state.data.clone();
        self.nodes = state.nodes.clone();
        self.root = state.root;
        self.bound = state.bound.clone();
        self.added_groups = state.added_groups.clone();
        self.revision += 1;
    }

    /// The datasets packet holding the form's data as it is now. A data group added that's
    /// still empty says it's a group (`xfa:dataNode="dataGroup"`, as Reader writes it), so it
    /// reads back as one rather than as an empty value.
    pub(crate) fn datasets(&self) -> Vec<u8> {
        let empty: Vec<XmlId> = self
            .added_groups
            .iter()
            .copied()
            .filter(|&g| self.data.children(g).next().is_none() && self.data.attr(g, "dataNode").is_none())
            .collect();
        if empty.is_empty() {
            return self.data.write();
        }
        let mut data = self.data.clone();
        for g in empty {
            data.set_attr(g, "dataNode", Some(DATA_NAMESPACE), "dataGroup");
        }
        data.write()
    }

    /// The packets that save the form as it is now: its data, and its form state (which
    /// sections show, how many instances each repeating subform has, the values of unbound
    /// fields) with the checksum that makes Reader, and [`Form::read`], apply it to this
    /// template and data.
    ///
    /// The form packet is written as Reader writes it: the root subform, then every subform,
    /// page set and page area in the template's order, each named subform's instances after an
    /// `instanceManager` (`_Name`, also when there are none); `presence` where it differs from
    /// the template's; an unbound field's value, where it differs from its default, as
    /// `<value override="1">` (an unbound exclusion group's on its fields). A field, exclusion group or draw is written only
    /// with something to say, or when a later one of its kind and name has (the form state
    /// is matched by kind, name and place).
    pub(crate) fn saved_packets(&self) -> SavedPackets {
        let datasets = self.datasets();
        let checksum = self.digest.checksum(&datasets);
        let mut out = format!(
            "<form checksum=\"{}\" xmlns=\"{}\">",
            escape(&checksum, true),
            escape(&self.state_namespace, true)
        );
        self.write_state(self.root, &mut out);
        out.push_str("</form>");
        SavedPackets { datasets, form: out.into_bytes() }
    }

    /// Writes node `id`'s element of the form packet, with what it holds.
    fn write_state(&self, id: NodeId, out: &mut String) {
        let node = &self.nodes[id.0];
        let t = &self.template;
        let element = node.kind.element();
        out.push('<');
        out.push_str(element);
        if let Some(name) = &node.name {
            out.push_str(&format!(" name=\"{}\"", escape(name, true)));
        }
        if self.presence_changed(id) {
            out.push_str(&format!(" presence=\"{}\"", node.presence.as_str()));
        }
        let mut body = String::new();
        if let Some(value) = self.overriding_value(id) {
            let content = t.child(node.template, "value").and_then(|v| t.children(v).next());
            let content = content.map_or("text", |c| t.name(c));
            match value {
                Some(v) => {
                    body += &format!("<value override=\"1\"><{content}>{}</{content}></value>", escape(&v, false))
                }
                None => body += "<value override=\"1\"/>",
            }
        }
        // What it holds, in the template's order: each template element's nodes (a repeating
        // subform's instances).
        let mut entries: Vec<StateEntry> = Vec::new();
        for tc in t.children(node.template) {
            let Some(kind) = Kind::of(t.name(tc)) else { continue };
            if kind == Kind::Subform
                && let Some(name) = t.attr(tc, "name")
            {
                entries.push(StateEntry::InstanceManager(format!("_{name}")));
            }
            for &c in node.children.iter().filter(|&&c| self.nodes[c.0].template == tc) {
                entries.push(StateEntry::Node { id: c, has_state: self.has_state(c) });
            }
        }
        // Each (kind, name) is written up to its last one that has something to say.
        let key = |c: NodeId| (self.nodes[c.0].kind, self.nodes[c.0].name.as_deref());
        for (i, entry) in entries.iter().enumerate() {
            match *entry {
                StateEntry::InstanceManager(ref name) => {
                    body += &format!("<instanceManager name=\"{}\"/>", escape(name, true))
                }
                StateEntry::Node { id: c, .. } => {
                    let later_has_state = entries[i..]
                        .iter()
                        .any(|e| matches!(*e, StateEntry::Node { id: later, has_state: true } if key(later) == key(c)));
                    if later_has_state {
                        self.write_state(c, &mut body);
                    }
                }
            }
        }
        if body.is_empty() {
            out.push_str("/>");
        } else {
            out.push('>');
            out.push_str(&body);
            out.push_str("</");
            out.push_str(element);
            out.push('>');
        }
    }

    /// Does node `id` have something to say in the form packet? Subforms, page sets and page
    /// areas always do (their instances count); a field, exclusion group or draw if its
    /// presence differs from the template's, it has a value to override, or (an exclusion
    /// group) one of its fields has something to say.
    fn has_state(&self, id: NodeId) -> bool {
        let node = &self.nodes[id.0];
        match node.kind {
            Kind::Subform | Kind::PageSet | Kind::PageArea => true,
            Kind::Field | Kind::ExclGroup | Kind::Draw => {
                self.presence_changed(id)
                    || self.overriding_value(id).is_some()
                    || node.children.iter().any(|&c| self.has_state(c))
            }
        }
    }

    /// Does node `id`'s presence differ from the template's?
    fn presence_changed(&self, id: NodeId) -> bool {
        let node = &self.nodes[id.0];
        node.presence != Presence::parse(self.template.attr(node.template, "presence"))
    }

    /// The value the form packet must give field `id` (Some(None) clears it): an unbound
    /// one's, if it isn't the default. An unbound exclusion group's value, if it isn't the
    /// default, goes on its fields, as XFA keeps it: the field that's on gets its on value, the
    /// others none. The group itself gets none.
    fn overriding_value(&self, id: NodeId) -> Option<Option<String>> {
        let node = &self.nodes[id.0];
        let own = |n: &Node| match &n.value {
            Value::Own(v) => (*v != self.default_value(n.template)).then(|| v.clone()),
            _ => None,
        };
        match node.parent.map(|p| &self.nodes[p.0]) {
            Some(group) if group.kind == Kind::ExclGroup => {
                let chosen = own(group)?;
                let on = self.on_value(id);
                Some(chosen.filter(|c| *c == on))
            }
            _ if node.kind == Kind::ExclGroup => None,
            _ => own(node),
        }
    }

    /// Does the template keep the reader from changing field `id`: its `access`, or a
    /// container's, is `readOnly`, `protected` or `nonInteractive`?
    pub(crate) fn is_read_only(&self, id: NodeId) -> bool {
        let mut at = Some(id);
        while let Some(n) = at {
            let t = self.nodes[n.0].template;
            if matches!(self.template.attr(t, "access"), Some("readOnly" | "protected" | "nonInteractive")) {
                return true;
            }
            at = self.nodes[n.0].parent;
        }
        false
    }

    /// Template field `t`'s picture in its `parent` element (`format`: its display picture, `ui`:
    /// its edit picture), if it has one.
    fn picture(&self, t: XmlId, parent: &str) -> Option<String> {
        let picture = self.template.child(t, parent).and_then(|f| self.template.child(f, "picture"))?;
        Some(self.template.text(picture)).filter(|p| !p.trim().is_empty())
    }

    /// See [`Form::limit_typed`].
    pub(crate) fn limit_typed(&self, id: NodeId, typed: &str) -> Vec<(usize, char)> {
        let t = self.nodes[id.0].template;
        let control = self.control(id);
        let display = self.picture(t, "format");
        let max = match control {
            Some(Control::Text { comb: Some(cells), .. }) if cells > 0 => Some(cells),
            _ if display.is_none() => self.max_chars(id),
            _ => None,
        };
        let number = (control == Some(Control::Numeric)).then(|| {
            let pictures: Vec<String> = [self.picture(t, "ui"), display].into_iter().flatten().collect();
            crate::picture::number_takes(&pictures, self.category(t), &self.locale)
        });
        let mut kept: Vec<(usize, char)> =
            typed.char_indices().filter(|&(_, c)| number.as_ref().is_none_or(|takes| takes(c))).collect();
        if let Some(max) = max {
            kept.truncate(max);
        }
        kept
    }

    /// See [`Form::is_visible`].
    pub(crate) fn is_visible(&self, id: NodeId) -> bool {
        let mut at = Some(id);
        while let Some(n) = at {
            if self.nodes[n.0].presence != Presence::Visible {
                return false;
            }
            at = self.nodes[n.0].parent;
        }
        true
    }

    /// The most characters field `id` takes, as its value's `maxChars` says; None for no limit.
    fn max_chars(&self, id: NodeId) -> Option<usize> {
        let t = self.nodes[id.0].template;
        let content = self.template.child(t, "value").and_then(|v| self.template.children(v).next())?;
        self.template.attr(content, "maxChars")?.trim().parse().ok().filter(|&n| n > 0)
    }

    /// Node `id`'s uid: unlike its id, never another node's, whatever was undone (restored).
    pub(crate) fn uid(&self, id: NodeId) -> u64 {
        self.nodes[id.0].uid
    }

    /// Is `id` bound to data (its value is saved in the data, not the form state)?
    pub(crate) fn is_bound(&self, id: NodeId) -> bool {
        matches!(self.nodes[id.0].value, Value::Data(_))
    }

    /// The node `path` names from the root: names joined by dots, each with an optional `[n]`
    /// for the n-th (from 0) of that name; the root subform's name comes first. Unnamed
    /// subforms are looked through, as in Reader's scripts.
    pub(crate) fn resolve(&self, path: &str) -> Option<NodeId> {
        let mut steps = path.split('.');
        let (first, index) = step(steps.next()?)?;
        let root = &self.nodes[self.root.0];
        if root.name.as_deref() != Some(first) || index != 0 {
            return None;
        }
        steps.try_fold(self.root, |at, s| {
            let (name, index) = step(s)?;
            self.named_children(at, name).into_iter().nth(index)
        })
    }

    /// The children of `id` named `name`, looking through unnamed subforms, in order.
    pub(crate) fn named_children(&self, id: NodeId, name: &str) -> Vec<NodeId> {
        let mut out = Vec::new();
        for &c in &self.nodes[id.0].children {
            let node = &self.nodes[c.0];
            match &node.name {
                Some(n) if n == name => out.push(c),
                None if matches!(node.kind, Kind::Subform | Kind::PageSet | Kind::PageArea) => {
                    out.extend(self.named_children(c, name))
                }
                _ => {}
            }
        }
        out
    }

    /// Is `id` a node of the form as it is now: in its tree (not removed with an instance, nor
    /// made by an edit that a [`Model::restore`] undid)?
    pub(crate) fn is_attached(&self, id: NodeId) -> bool {
        let mut at = id;
        loop {
            let Some(node) = self.nodes.get(at.0) else { return false };
            match node.parent {
                None => return at == self.root,
                Some(p) if self.nodes.get(p.0).is_some_and(|p| p.children.contains(&at)) => at = p,
                Some(_) => return false,
            }
        }
    }

    /// Counts the changes to the form's values, presence, required marks and instances (and
    /// [`Model::restore`]s): it differs after anything changed.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Shows or hides node `id`. Returns whether it changed.
    pub(crate) fn set_presence(&mut self, id: NodeId, presence: Presence) -> bool {
        if self.nodes[id.0].presence == presence {
            return false;
        }
        self.nodes[id.0].presence = presence;
        self.revision += 1;
        true
    }

    /// Whether node `id` requires a value: `disabled`, `warning` or `error` (its `validate`'s
    /// `nullTest`, or what a script set).
    pub(crate) fn mandatory(&self, id: NodeId) -> &str {
        &self.nodes[id.0].mandatory
    }

    /// Sets whether node `id` requires a value (see [`Model::mandatory`]).
    pub(crate) fn set_mandatory(&mut self, id: NodeId, mandatory: &str) {
        if self.nodes[id.0].mandatory != mandatory {
            self.nodes[id.0].mandatory = mandatory.into();
            self.revision += 1;
        }
    }

    /// Can the reader give field or exclusion group `id` a value: the template doesn't make it
    /// read-only, and its control takes one (not a button, image or signature field)?
    pub(crate) fn takes_value(&self, id: NodeId) -> bool {
        let node = &self.nodes[id.0];
        let control = self.ui(node.template);
        match node.kind {
            Kind::ExclGroup => !self.is_read_only(id),
            Kind::Field => !self.is_read_only(id) && !matches!(control, Some("button" | "imageEdit" | "signature")),
            _ => false,
        }
    }

    /// The exclusion group radio button `id` is in, if it's one.
    pub(crate) fn exclusion_group(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id.0].parent.filter(|&p| self.nodes[p.0].kind == Kind::ExclGroup)
    }

    /// Does node `id` require a value: is its `nullTest` (or what a script set) `error`?
    /// A radio button's requirement is its group's: it's never required itself.
    pub(crate) fn is_required(&self, id: NodeId) -> bool {
        self.mandatory(id) == "error" && self.exclusion_group(id).is_none()
    }

    /// What's wrong with the value of each field and exclusion group the reader can change (it
    /// shows, and [`Model::takes_value`]), in the template's order (see [`Model::problem`]).
    ///
    /// Of the page areas, only what the form view shows counts: the first one's header
    /// ([`Model::header`]), which comes first.
    pub(crate) fn problems(&self) -> Vec<(NodeId, Problem)> {
        let mut out = Vec::new();
        let header: Vec<NodeId> =
            self.header().map(|h| h.items.into_iter().map(|(id, _)| id).collect()).unwrap_or_default();
        for top in header.into_iter().chain([self.root]) {
            let mut stack = vec![top];
            while let Some(n) = stack.pop() {
                let node = &self.nodes[n.0];
                // What doesn't show (also invisible: it takes its room unseen) can't be filled
                // in, nor can the page areas but for the header.
                if node.presence != Presence::Visible || matches!(node.kind, Kind::PageSet | Kind::PageArea) {
                    continue;
                }
                if let Some(p) = self.problem(n).filter(|_| self.takes_value(n)) {
                    out.push((n, p));
                }
                stack.extend(node.children.iter().rev());
            }
        }
        out
    }

    /// What's wrong with the value of field or exclusion group `id`, if anything: it's
    /// required and has none, or it has one that doesn't fit (see [`Model::fits`]).
    pub(crate) fn problem(&self, id: NodeId) -> Option<Problem> {
        let node = &self.nodes[id.0];
        if !matches!(node.kind, Kind::Field | Kind::ExclGroup) {
            return None;
        }
        match self.value(id) {
            None if self.is_required(id) => Some(Problem::Missing),
            Some(value) if node.kind == Kind::Field && !self.fits(node.template, &value) => Some(Problem::Invalid),
            _ => None,
        }
    }

    /// Does `value` fit field `t`: every picture it has (its `validate`'s, display and edit
    /// pictures), or without any, is it the date, time or number the field holds? A list's or
    /// a checkbox's value always fits.
    fn fits(&self, t: XmlId, value: &str) -> bool {
        if matches!(self.ui(t), Some("choiceList" | "checkButton" | "button")) {
            return true;
        }
        let x = &self.template;
        let category = self.category(t);
        let pictures: Vec<String> = [("validate", "picture"), ("format", "picture"), ("ui", "picture")]
            .into_iter()
            .filter_map(|(holder, picture)| x.child(x.child(t, holder)?, picture))
            .map(|p| x.text(p))
            .filter(|p| !p.trim().is_empty())
            .collect();
        if !pictures.is_empty() {
            return pictures.iter().all(|p| crate::picture::fits(p, value, category, &self.locale));
        }
        match category {
            Category::Date => crate::picture::fits("YYYY-MM-DD", value, category, &self.locale),
            Category::Time => {
                ["HH:MM", "HH:MM:SS"].iter().any(|p| crate::picture::fits(p, value, category, &self.locale))
            }
            Category::Num => value.trim().parse::<f64>().is_ok_and(f64::is_finite),
            Category::Text => true,
        }
    }

    /// Does field `id` hold a number (its value or its control says so)?
    pub(crate) fn is_numeric(&self, id: NodeId) -> bool {
        self.category(self.nodes[id.0].template) == Category::Num
    }

    /// Node `id`'s place among its parent's children of its kind and name, from 0 (an
    /// instance's number).
    pub(crate) fn index(&self, id: NodeId) -> usize {
        let node = &self.nodes[id.0];
        let Some(parent) = node.parent else { return 0 };
        let same = |&&c: &&NodeId| self.nodes[c.0].kind == node.kind && self.nodes[c.0].name == node.name;
        self.nodes[parent.0].children.iter().filter(same).position(|&c| c == id).unwrap_or(0)
    }

    /// The node holding the instances of the subform named `name` that `parent` holds: `parent`
    /// if its template holds such a subform, else the first unnamed subform in it that does
    /// (looking through unnamed subforms); None if there's none.
    pub(crate) fn instance_parent(&self, parent: NodeId, name: &str) -> Option<NodeId> {
        if self.repeating_template(parent, name).is_some() {
            return Some(parent);
        }
        self.nodes[parent.0]
            .children
            .iter()
            .filter(|&&c| self.nodes[c.0].kind == Kind::Subform && self.nodes[c.0].name.is_none())
            .find_map(|&c| self.instance_parent(c, name))
    }

    /// The template subform named `name` directly in node `parent`'s template.
    fn repeating_template(&self, parent: NodeId, name: &str) -> Option<XmlId> {
        let t = self.nodes[parent.0].template;
        self.template
            .children(t)
            .find(|&c| self.template.name(c) == "subform" && self.template.attr(c, "name") == Some(name))
    }

    /// The instances of the subform named `name` that `parent` holds, in order.
    pub(crate) fn instances(&self, parent: NodeId, name: &str) -> Vec<NodeId> {
        self.nodes[parent.0]
            .children
            .iter()
            .copied()
            .filter(|&c| self.nodes[c.0].kind == Kind::Subform && self.nodes[c.0].name.as_deref() == Some(name))
            .collect()
    }

    /// How often the subform named `name` in `parent` may occur: at least the first, at most
    /// the second (None: no limit). None if `parent` holds no such subform.
    pub(crate) fn occur(&self, parent: NodeId, name: &str) -> Option<(usize, Option<usize>)> {
        let occur = Occur::of(&self.template, self.repeating_template(parent, name)?);
        Some((occur.min, occur.max))
    }

    /// Adds an instance of the subform named `name` in `parent` after its last one, with new
    /// data. Returns it; None at its `occur`'s `max`.
    pub(crate) fn add_instance(&mut self, parent: NodeId, name: &str) -> Option<NodeId> {
        let (_, max) = self.occur(parent, name)?;
        let count = self.instances(parent, name).len();
        if max.is_some_and(|m| count >= m) {
            return None;
        }
        self.set_instances(parent, name, count + 1);
        let instances = self.instances(parent, name);
        if instances.len() != count + 1 {
            return None;
        }
        self.revision += 1;
        instances.last().copied()
    }

    /// Removes instance `index` (from 0) of the subform named `name` in `parent`, with the
    /// data that's its own. Returns whether it did: not below its `occur`'s `min`.
    pub(crate) fn remove_instance(&mut self, parent: NodeId, name: &str, index: usize) -> bool {
        let Some((min, _)) = self.occur(parent, name) else { return false };
        let instances = self.instances(parent, name);
        let Some(&gone) = instances.get(index).filter(|_| instances.len() > min) else { return false };
        self.nodes[parent.0].children.retain(|&c| c != gone);
        for d in self.own_data(gone) {
            self.data.detach(d);
            self.bound.remove(&d);
        }
        self.revision += 1;
        true
    }

    /// Moves instance `from` of the subform named `name` in `parent` to place `to` (both from
    /// 0), with the data that's its own. Returns whether it moved.
    pub(crate) fn move_instance(&mut self, parent: NodeId, name: &str, from: usize, to: usize) -> bool {
        let instances = self.instances(parent, name);
        if from >= instances.len() || to >= instances.len() || from == to {
            return false;
        }
        let mut order = instances.clone();
        let moved = order.remove(from);
        order.insert(to, moved);
        let places: Vec<usize> = self.nodes[parent.0]
            .children
            .iter()
            .enumerate()
            .filter(|(_, c)| instances.contains(c))
            .map(|(i, _)| i)
            .collect();
        for (&place, &instance) in places.iter().zip(&order) {
            self.nodes[parent.0].children[place] = instance;
        }
        let data: Vec<XmlId> = order.iter().flat_map(|&i| self.own_data(i)).collect();
        if let Some(holder) = data.first().and_then(|&d| self.data.parent(d)) {
            self.data.rearrange(holder, &data);
        }
        self.revision += 1;
        true
    }

    /// Makes the instances of the subform named `name` in `parent` `count` (within its
    /// `occur`), adding them at the end or removing them from it.
    pub(crate) fn set_instance_count(&mut self, parent: NodeId, name: &str, count: usize) {
        while self.instances(parent, name).len() < count {
            if self.add_instance(parent, name).is_none() {
                break;
            }
        }
        while self.instances(parent, name).len() > count {
            let last = self.instances(parent, name).len() - 1;
            if !self.remove_instance(parent, name, last) {
                break;
            }
        }
    }

    /// The data elements that belong to instance `id` alone (its group, or the values its
    /// fields bind to in a shared group), which go and move with it.
    fn own_data(&self, id: NodeId) -> Vec<XmlId> {
        let node = &self.nodes[id.0];
        match node.kind {
            Kind::Subform => match self.binding(node.template) {
                Binding::Once(_) => vec![node.scope],
                // Its group is every instance's; what its fields bind to in it is theirs.
                Binding::DataRef(_) | Binding::None | Binding::Global(_) => {
                    node.children.iter().flat_map(|&c| self.own_data(c)).collect()
                }
            },
            Kind::Field | Kind::ExclGroup => match (&node.value, self.binding(node.template)) {
                (&Value::Data(d), Binding::Once(_)) => vec![d],
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    // --- The merge ---

    fn merge(template: Xml, data: Option<Xml>) -> Model {
        let mut data = data.unwrap_or_else(|| {
            let mut d = Xml::new("datasets", Some(DATA_NAMESPACE));
            let root = d.root();
            d.append(root, "data", Some(DATA_NAMESPACE));
            d
        });
        let found = data.children(data.root()).find(|&c| data.name(c) == "data");
        let data_root = match found {
            Some(d) => d,
            None => {
                let root = data.root();
                data.append(root, "data", Some(DATA_NAMESPACE))
            }
        };
        let mut form = Model {
            template,
            data,
            data_root,
            nodes: Vec::new(),
            root: NodeId(0),
            bound: HashSet::new(),
            added_groups: HashSet::new(),
            state_applied: false,
            digest: TemplateDigest::new(b""),
            state_namespace: FORM_NAMESPACE.into(),
            locale: Locale::default(),
            revision: 0,
            next_uid: 0,
        };
        let root_subform = form.template.child(form.template.root(), "subform");
        let root = match root_subform {
            Some(t) => {
                let scope = form.group_for(t, data_root);
                form.instance(t, None, scope)
            }
            None => {
                let t = form.template.root();
                form.push(Kind::Subform, t, None, data_root, Value::None)
            }
        };
        form.root = root;
        form
    }

    fn push(&mut self, kind: Kind, template: XmlId, parent: Option<NodeId>, scope: XmlId, value: Value) -> NodeId {
        let t = &self.template;
        let validate = t.child(template, "validate");
        let mandatory = validate.and_then(|v| t.attr(v, "nullTest")).unwrap_or("disabled").to_string();
        self.nodes.push(Node {
            kind,
            name: t.attr(template, "name").map(Into::into),
            presence: Presence::parse(t.attr(template, "presence")),
            parent,
            children: Vec::new(),
            template,
            scope,
            value,
            mandatory,
            uid: self.next_uid,
        });
        self.next_uid += 1;
        let id = NodeId(self.nodes.len() - 1);
        if let Some(p) = parent {
            self.nodes[p.0].children.push(id);
        }
        id
    }

    /// One instance of container `t` (a subform, page set or page area) under `parent`, binding
    /// in data group `scope`, with everything it holds.
    fn instance(&mut self, t: XmlId, parent: Option<NodeId>, scope: XmlId) -> NodeId {
        let kind = Kind::of(self.template.name(t)).unwrap_or(Kind::Subform);
        let id = self.push(kind, t, parent, scope, Value::None);
        let children: Vec<XmlId> = self.template.children(t).collect();
        // The page set binds last but keeps its place among the children.
        let mut page_sets = Vec::new();
        for c in children {
            if self.template.name(c) == "pageSet" {
                page_sets.push((self.nodes[id.0].children.len(), c));
            } else {
                self.child(c, id, scope);
            }
        }
        for (at, c) in page_sets.into_iter().rev() {
            let before = self.nodes[id.0].children.len();
            self.child(c, id, scope);
            self.move_added(id, before, at);
        }
        id
    }

    /// Merges template element `t` under `parent`, in data group `scope`.
    fn child(&mut self, t: XmlId, parent: NodeId, scope: XmlId) {
        match self.template.name(t) {
            "subform" => {
                self.subform(t, parent, scope);
            }
            "pageSet" | "pageArea" => {
                self.instance(t, Some(parent), scope);
            }
            "field" | "exclGroup" => {
                let in_group = self.nodes[parent.0].kind == Kind::ExclGroup;
                let value = if in_group { Value::Own(None) } else { self.bind_value(t, scope) };
                let kind = Kind::of(self.template.name(t)).unwrap();
                let id = self.push(kind, t, Some(parent), scope, value);
                if kind == Kind::ExclGroup {
                    for c in self.template.children(t).collect::<Vec<_>>() {
                        if self.template.name(c) == "field" {
                            self.child(c, id, scope);
                        }
                    }
                }
            }
            "draw" => {
                self.push(Kind::Draw, t, Some(parent), scope, Value::None);
            }
            _ => {}
        }
    }

    /// Merges repeating or single subform `t`: its instances under `parent`.
    fn subform(&mut self, t: XmlId, parent: NodeId, scope: XmlId) {
        let occur = Occur::of(&self.template, t);
        let count = match self.binding(t) {
            Binding::Once(name) => {
                let groups: Vec<XmlId> = self.unbound(scope, &name, true).into_iter().take(occur.max_count()).collect();
                let count = occur.clamp(if groups.is_empty() { occur.initial } else { groups.len() });
                for i in 0..count {
                    let group = match groups.get(i) {
                        Some(&g) => g,
                        None => self.add_group(scope, &name),
                    };
                    self.bound.insert(group);
                    self.instance(t, Some(parent), group);
                }
                return;
            }
            Binding::DataRef(path) => {
                let found = self.find_path(scope, &path, true);
                let count = occur.clamp(if found.is_some() { 1 } else { occur.initial });
                if count > 0 {
                    let group = found.unwrap_or_else(|| self.path(scope, &path, true));
                    for _ in 0..count {
                        self.instance(t, Some(parent), group);
                    }
                }
                return;
            }
            Binding::None | Binding::Global(_) => {
                let mut taken = 0;
                while taken < occur.max_count() && self.would_take(t, scope) {
                    self.instance(t, Some(parent), scope);
                    taken += 1;
                }
                let count = occur.clamp(if taken == 0 { occur.initial } else { taken });
                count.saturating_sub(taken)
            }
        };
        for _ in 0..count {
            self.instance(t, Some(parent), scope);
        }
    }

    /// Would an instance of transparent subform `t` take some unbound data in `scope`? (It
    /// must, or adding instances while it would never ends.)
    fn would_take(&self, t: XmlId, scope: XmlId) -> bool {
        self.template.children(t).any(|c| {
            let subform = self.template.name(c) == "subform";
            if !subform && !matches!(self.template.name(c), "field" | "exclGroup") {
                return false;
            }
            if subform && Occur::of(&self.template, c).max == Some(0) {
                return false;
            }
            match self.binding(c) {
                Binding::Once(name) => !self.unbound(scope, &name, subform).is_empty(),
                Binding::None | Binding::Global(_) if subform => self.would_take(c, scope),
                _ => false,
            }
        })
    }

    /// The value field or exclusion group `t` binds to in `scope`.
    fn bind_value(&mut self, t: XmlId, scope: XmlId) -> Value {
        let found = match self.binding(t) {
            Binding::None => return Value::Own(self.default_value(t)),
            Binding::Once(name) => self.unbound(scope, &name, false).first().copied().ok_or(name),
            Binding::Global(name) => {
                let in_scope = self.data.children(scope).find(|&d| self.data.name(d) == name && !self.is_group(d));
                // Anywhere under `xfa:data`, not `xfa:data` itself.
                let anywhere = || {
                    self.data
                        .descendants(self.data_root)
                        .into_iter()
                        .skip(1)
                        .find(|&d| self.data.name(d) == name && !self.is_group(d))
                };
                in_scope.or_else(anywhere).ok_or(name)
            }
            Binding::DataRef(path) => match self.find_path(scope, &path, false) {
                Some(v) => Ok(v),
                None => {
                    let v = self.path(scope, &path, false);
                    if let Some(default) = self.default_value(t) {
                        self.data.set_text(v, &default);
                    }
                    Ok(v)
                }
            },
        };
        let value = found.unwrap_or_else(|name| {
            let v = self.data.append(scope, &name, None);
            if let Some(default) = self.default_value(t) {
                self.data.set_text(v, &default);
            }
            v
        });
        self.bound.insert(value);
        Value::Data(value)
    }

    /// The data group named by template container `t` directly under `scope` (the root
    /// subform's), added if there's none.
    fn group_for(&mut self, t: XmlId, scope: XmlId) -> XmlId {
        match self.template.attr(t, "name").map(str::to_string) {
            Some(name) => self.take_group(scope, &name),
            None => scope,
        }
    }

    /// The first unbound data group `name` in `scope`, added if there's none, now bound.
    fn take_group(&mut self, scope: XmlId, name: &str) -> XmlId {
        let group = self.unbound(scope, name, true).first().copied();
        let group = group.unwrap_or_else(|| self.add_group(scope, name));
        self.bound.insert(group);
        group
    }

    /// The data element `path` (`A.B`, from a `$.A.B` reference) names from `scope`, added as
    /// needed; a group if `group`.
    fn path(&mut self, scope: XmlId, path: &str, group: bool) -> XmlId {
        if let Some(found) = self.find_path(scope, path, group) {
            return found;
        }
        let names: Vec<&str> = path.split('.').collect();
        let mut at = scope;
        for (i, name) in names.iter().enumerate() {
            let last = i == names.len() - 1;
            let want_group = !last || group;
            let found =
                self.data.children(at).find(|&d| self.data.name(d) == *name && (self.is_group(d) == want_group));
            at = match found {
                Some(d) => d,
                None if want_group => self.add_group(at, name),
                None => self.data.append(at, name, None),
            };
        }
        at
    }

    /// The data element `path` names from `scope`, if it's there.
    fn find_path(&self, scope: XmlId, path: &str, group: bool) -> Option<XmlId> {
        let names: Vec<&str> = path.split('.').collect();
        names.iter().enumerate().try_fold(scope, |at, (i, name)| {
            let want_group = i < names.len() - 1 || group;
            self.data.children(at).find(|&d| self.data.name(d) == *name && self.is_group(d) == want_group)
        })
    }

    /// A new data group `name` at the end of `scope`.
    fn add_group(&mut self, scope: XmlId, name: &str) -> XmlId {
        let group = self.data.append(scope, name, None);
        self.added_groups.insert(group);
        group
    }

    /// The unbound data groups (or values) named `name` directly in `scope`, in order.
    fn unbound(&self, scope: XmlId, name: &str, group: bool) -> Vec<XmlId> {
        self.data
            .children(scope)
            .filter(|&d| self.data.name(d) == name && self.is_group(d) == group && !self.bound.contains(&d))
            .collect()
    }

    /// Is data element `d` a group (it holds elements, or says so) rather than a value?
    fn is_group(&self, d: XmlId) -> bool {
        // A record right under `xfa:data` is a group even when empty.
        if self.added_groups.contains(&d) || self.data.parent(d) == Some(self.data_root) {
            return true;
        }
        match self.data.get(d).attributes.iter().find(|a| a.name == "dataNode") {
            Some(a) => a.value == "dataGroup",
            None => self.data.children(d).next().is_some() && self.data.attr(d, "contentType").is_none(),
        }
    }

    /// How template element `t` binds.
    fn binding(&self, t: XmlId) -> Binding {
        let name = self.template.attr(t, "name");
        let bind = self.template.child(t, "bind");
        let r#match = bind.and_then(|b| self.template.attr(b, "match")).unwrap_or("once");
        match (r#match, name) {
            ("dataRef", _) => {
                let r = bind.and_then(|b| self.template.attr(b, "ref")).unwrap_or_default();
                match r.strip_prefix("$.") {
                    Some(path) => Binding::DataRef(path.into()),
                    None => Binding::None,
                }
            }
            (_, None) | ("none", _) => Binding::None,
            ("global", Some(n)) => Binding::Global(n.into()),
            (_, Some(n)) => Binding::Once(n.into()),
        }
    }

    /// The default value of field `t`: the content of its `<value>`, None if empty.
    fn default_value(&self, t: XmlId) -> Option<String> {
        let value = self.template.child(t, "value")?;
        let content = self.template.children(value).next()?;
        Some(self.template.text(content)).filter(|s| !s.is_empty())
    }

    // --- The form state ---

    /// Applies form packet `state`: instance counts, presence and the values of unbound fields.
    fn apply_state(&mut self, state: &Xml) {
        if let Some(top) = state.children(state.root()).find(|&c| state.name(c) == "subform") {
            let root = self.root;
            if state.attr(top, "name") == self.nodes[root.0].name.as_deref() {
                self.apply(state, top, root);
            }
        }
    }

    /// Applies form packet element `s` to node `id`, and its children to `id`'s.
    fn apply(&mut self, state: &Xml, s: XmlId, id: NodeId) {
        if let Some(p) = state.attr(s, "presence") {
            self.nodes[id.0].presence = Presence::parse(Some(p));
        }
        if self.nodes[id.0].kind == Kind::ExclGroup && matches!(self.nodes[id.0].value, Value::Own(_)) {
            // Its value is on its fields: the one whose value is its own on value is on; none,
            // and it's off (the others may hold their off values). Each entry is matched to its
            // field by name and place.
            let fields: Vec<NodeId> =
                self.nodes[id.0].children.iter().copied().filter(|&c| self.nodes[c.0].kind == Kind::Field).collect();
            let mut seen: Vec<Option<&str>> = Vec::new();
            let mut any = false;
            let mut on = None;
            for c in state.children(s).filter(|&c| state.name(c) == "field") {
                let name = state.attr(c, "name");
                let nth = seen.iter().filter(|&&n| n == name).count();
                seen.push(name);
                let Some(v) = state.child(c, "value").filter(|&v| state.attr(v, "override") == Some("1")) else {
                    continue;
                };
                any = true;
                let text = state.children(v).next().map(|content| state.text(content)).unwrap_or_default();
                let field = fields.iter().copied().filter(|&f| self.nodes[f.0].name.as_deref() == name).nth(nth);
                let on_value = field.map(|f| self.on_value(f));
                if on.is_none() && on_value.as_deref() == Some(text.as_str()) {
                    on = Some(text);
                }
            }
            if any {
                self.nodes[id.0].value = Value::Own(on);
            }
        }
        let in_group = self.nodes[id.0].parent.is_some_and(|p| self.nodes[p.0].kind == Kind::ExclGroup);
        if !in_group
            && matches!(self.nodes[id.0].value, Value::Own(_))
            && let Some(value) = state.child(s, "value")
            && state.attr(value, "override") == Some("1")
        {
            // An empty `<value override="1"/>` clears the field.
            let text = state.children(value).next().map(|content| state.text(content)).unwrap_or_default();
            self.nodes[id.0].value = Value::Own(Some(text).filter(|t| !t.is_empty()));
        }
        let entries: Vec<(Kind, Option<String>, XmlId)> = state
            .children(s)
            .filter_map(|c| Some((Kind::of(state.name(c))?, state.attr(c, "name").map(Into::into), c)))
            .collect();
        // Instance counts first: how many subforms of each name the packet holds, also none
        // after an `instanceManager` (`_Name`) of its own.
        let mut names: Vec<String> = Vec::new();
        for c in state.children(s) {
            let name = match state.name(c) {
                "subform" => state.attr(c, "name"),
                "instanceManager" => state.attr(c, "name").and_then(|n| n.strip_prefix('_')),
                _ => None,
            };
            if let Some(name) = name.filter(|n| !names.iter().any(|m| m == n)) {
                names.push(name.into());
            }
        }
        for name in names {
            let count = entries.iter().filter(|(k, n, _)| *k == Kind::Subform && n.as_deref() == Some(&name)).count();
            self.set_instances(id, &name, count);
        }
        let mut seen: Vec<(Kind, Option<String>, usize)> = Vec::new();
        for (kind, name, c) in entries {
            let nth = match seen.iter_mut().find(|(k, n, _)| *k == kind && *n == name) {
                Some(entry) => {
                    entry.2 += 1;
                    entry.2
                }
                None => {
                    seen.push((kind, name.clone(), 0));
                    0
                }
            };
            let target = self.nodes[id.0]
                .children
                .iter()
                .copied()
                .filter(|&n| self.nodes[n.0].kind == kind && self.nodes[n.0].name == name)
                .nth(nth);
            if let Some(target) = target {
                self.apply(state, c, target);
            }
        }
    }

    /// Makes the instances of the subform named `name` under `parent` `count` (within its
    /// `occur`), taking instances off the end or adding them after the last one (or where the
    /// template puts it, if there's none).
    fn set_instances(&mut self, parent: NodeId, name: &str, count: usize) {
        let parent_t = self.nodes[parent.0].template;
        let Some(t) = self
            .template
            .children(parent_t)
            .find(|&c| self.template.name(c) == "subform" && self.template.attr(c, "name") == Some(name))
        else {
            return;
        };
        let instances: Vec<NodeId> = self.nodes[parent.0]
            .children
            .iter()
            .copied()
            .filter(|&n| self.nodes[n.0].kind == Kind::Subform && self.nodes[n.0].name.as_deref() == Some(name))
            .collect();
        if instances.iter().any(|&i| self.nodes[i.0].template != t) {
            return;
        }
        let count = Occur::of(&self.template, t).clamp(count);
        for &extra in instances.iter().skip(count) {
            self.nodes[parent.0].children.retain(|&c| c != extra);
            // Its data go with it, as with an instance removed.
            for d in self.own_data(extra) {
                self.data.detach(d);
                self.bound.remove(&d);
            }
        }
        if count <= instances.len() {
            return;
        }
        let at = match instances.last() {
            Some(last) => self.nodes[parent.0].children.iter().position(|c| c == last).unwrap() + 1,
            None => {
                let order = |x: XmlId| self.template.children(parent_t).position(|c| c == x);
                let place = order(t);
                let children = &self.nodes[parent.0].children;
                children.iter().position(|c| order(self.nodes[c.0].template) > place).unwrap_or(children.len())
            }
        };
        let scope = self.nodes[parent.0].scope;
        let before = self.nodes[parent.0].children.len();
        for _ in instances.len()..count {
            let group = match self.binding(t) {
                Binding::Once(name) => self.take_group(scope, &name),
                Binding::DataRef(path) => self.path(scope, &path, true),
                Binding::None | Binding::Global(_) => scope,
            };
            self.instance(t, Some(parent), group);
        }
        self.move_added(parent, before, at);
    }

    /// Moves `parent`'s children from `before` on (just added) to `at`.
    fn move_added(&mut self, parent: NodeId, before: usize, at: usize) {
        let added: Vec<NodeId> = self.nodes[parent.0].children.drain(before..).collect();
        self.nodes[parent.0].children.splice(at..at, added);
    }
}

/// What a container's element of the form packet holds, in order.
enum StateEntry {
    /// An `instanceManager` (`_Name`) before a named subform's instances.
    InstanceManager(String),
    /// A node's element, written if it or a later one of its kind and name has something to
    /// say.
    Node { id: NodeId, has_state: bool },
}

/// The packets that save a form ([`Form::saved_packets`]): each one's XML, UTF-8 without a
/// declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedPackets {
    /// The data, with what the merge and the reader added.
    pub datasets: Vec<u8>,
    /// The form state, with its checksum over the template and `datasets`.
    pub form: Vec<u8>,
}

/// What a [`Form`] holds at one time, taken by [`Form::state`]: its data, its nodes with their
/// values and presence, and what of the data is bound.
#[derive(Debug, Clone)]
pub struct FormState {
    data: Xml,
    nodes: Vec<Node>,
    root: NodeId,
    bound: HashSet<XmlId>,
    added_groups: HashSet<XmlId>,
}

/// One step of a path: a name and an index.
fn step(s: &str) -> Option<(&str, usize)> {
    match s.strip_suffix(']').and_then(|s| s.split_once('[')) {
        Some((name, index)) => Some((name, index.parse().ok()?)),
        None => Some((s, 0)),
    }
}

/// How a template element binds to the data.
enum Binding {
    None,
    Once(String),
    Global(String),
    /// A plain reference's path, without its `$.`.
    DataRef(String),
}

/// How often a subform occurs: at least `min`, at most `max` (None: no limit), `initial`
/// times when the data has none.
#[derive(Debug, Clone, Copy)]
struct Occur {
    min: usize,
    max: Option<usize>,
    initial: usize,
}

impl Occur {
    /// `t`'s `occur`, with XFA's defaults: `min` 1, `max` its `min` (or 1 if neither is given),
    /// `initial` its `min`.
    fn of(template: &Xml, t: XmlId) -> Occur {
        let occur = template.child(t, "occur");
        let get = |a| occur.and_then(|o| template.attr(o, a)).and_then(|v| v.trim().parse::<i64>().ok());
        let min = get("min").map_or(1, |m| m.max(0) as usize);
        let max = match get("max") {
            Some(m) if m < 0 => None,
            Some(m) => Some((m as usize).max(min)),
            None if get("min").is_some() => Some(min.max(1)),
            None => Some(1),
        };
        let initial = get("initial").map_or(min, |i| i.max(0) as usize);
        Occur { min, max, initial }
    }

    fn max_count(self) -> usize {
        self.max.unwrap_or(usize::MAX)
    }

    fn clamp(self, n: usize) -> usize {
        n.max(self.min).min(self.max_count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The form of a template whose root subform `F` holds `body`, with data `data` (the
    /// elements under `xfa:data`) and form state `state` (under the form packet's `F`, with a
    /// matching checksum).
    fn form(body: &str, data: &str, state: Option<&str>) -> Model {
        let template = format!(
            r#"<template xmlns="http://www.xfa.org/schema/xfa-template/2.8/"><subform name="F">{body}</subform></template>"#
        );
        let datasets =
            format!(r#"<xfa:datasets xmlns:xfa="{DATA_NAMESPACE}"><xfa:data>{data}</xfa:data></xfa:datasets>"#);
        let state = state.map(|s| {
            let sum = crate::checksum(template.as_bytes(), datasets.as_bytes());
            format!(r#"<form checksum="{sum}" xmlns="http://www.xfa.org/schema/xfa-form/2.8/"><subform name="F">{s}</subform></form>"#)
        });
        let packets = Packets {
            template: template.as_bytes(),
            datasets: Some(datasets.as_bytes()),
            form: state.as_deref().map(str::as_bytes),
            locale_set: None,
        };
        let form = Model::read(&packets).unwrap();
        assert_eq!(form.state_applied(), state.is_some());
        form
    }

    fn count(form: &Model, parent: &str, name: &str) -> usize {
        form.named_children(form.resolve(parent).unwrap(), name).len()
    }

    fn value(form: &Model, path: &str) -> Option<String> {
        form.value(form.resolve(path).unwrap())
    }

    #[test]
    fn transparent_rows_stop_when_an_instance_would_take_nothing() {
        let body = r#"<subform name="Row"><bind match="none"/><occur max="-1"/><subform name="Inner"><occur min="0" max="0"/></subform></subform>"#;
        let form = form(body, "<F><Inner><X>1</X></Inner></F>", None);
        assert_eq!(count(&form, "F", "Row"), 1, "its initial instance, not one per loop");
    }

    #[test]
    fn an_optional_transparent_subform_without_data_takes_its_initial_count() {
        let body = r#"<subform name="Opt"><bind match="none"/><occur min="0"/><field name="A"/></subform>"#;
        assert_eq!(count(&form(body, "<F/>", None), "F", "Opt"), 0);
        assert_eq!(count(&form(body, "<F><A>x</A></F>", None), "F", "Opt"), 1, "data for it");
    }

    #[test]
    fn an_empty_overriding_value_clears_an_unbound_field() {
        let body = r#"<field name="Note"><bind match="none"/><value><text>Default</text></value></field>"#;
        assert_eq!(value(&form(body, "<F/>", None), "F.Note").as_deref(), Some("Default"));
        let cleared = form(body, "<F/>", Some(r#"<field name="Note"><value override="1"/></field>"#));
        assert_eq!(value(&cleared, "F.Note"), None);
    }

    #[test]
    fn a_bound_fields_empty_overriding_value_leaves_its_data() {
        // Adobe Reader writes bound fields as `<value override="1"/>` too (analysis 7.3).
        let body = r#"<field name="Name"/><field name="Note"><bind match="none"/></field>"#;
        let state = r#"<field name="Name"><value override="1"/></field><field name="Note"><value override="1"><text>Kept</text></value></field>"#;
        let form = form(body, "<F><Name>Ada</Name></F>", Some(state));
        assert_eq!(value(&form, "F.Name").as_deref(), Some("Ada"), "from the data");
        assert_eq!(value(&form, "F.Note").as_deref(), Some("Kept"));
    }

    #[test]
    fn an_empty_data_group_added_reads_back_as_a_group() {
        // A subform bound by name whose fields are all unbound gets an empty data group.
        let body =
            r#"<subform name="S"><occur min="0" max="3"/><field name="A"><bind match="none"/></field></subform>"#;
        let mut first = form(body, "<F/>", None);
        let root = first.root();
        first.add_instance(root, "S").unwrap();
        first.add_instance(root, "S").unwrap();
        let datasets = first.datasets();
        let text = std::str::from_utf8(&datasets).unwrap();
        assert!(text.contains(r#"<S xfa:dataNode="dataGroup"/><S xfa:dataNode="dataGroup"/>"#), "{text}");
        let template = r#"<template xmlns="http://www.xfa.org/schema/xfa-template/2.8/"><subform name="F">"#
            .to_string()
            + body
            + "</subform></template>";
        let again =
            Model::read(&Packets { template: template.as_bytes(), datasets: Some(&datasets), ..Packets::default() });
        let again = again.unwrap();
        assert_eq!(count(&again, "F", "S"), 2, "one instance per group, without a form state");
        assert_eq!(again.datasets(), datasets, "no group added again");
    }

    #[test]
    fn form_state_entries_the_template_lacks_are_left_out() {
        // As Reader writes them too: page numbers in the page set, and entries for nodes the
        // template doesn't have (another form's, or more than it has).
        let body = r#"<pageSet><pageArea name="P"><field name="Page"><bind match="none"/></field></pageArea></pageSet><field name="Note"><bind match="none"/></field>"#;
        let state = r#"<pageSet><pageArea name="P"><field name="Page"><value override="1"><text>1</text></value></field></pageArea><pageArea name="Q"/></pageSet><instanceManager name="_Gone"/><subform name="Gone"><field name="Note"><value override="1"><text>Lost</text></value></field></subform><field name="Note"><value override="1"><text>Kept</text></value></field><field name="Note"><value override="1"><text>Extra</text></value></field><draw name="Nothing" presence="visible"/>"#;
        let form = form(body, "<F/>", Some(state));
        assert_eq!(value(&form, "F.Note").as_deref(), Some("Kept"));
        assert_eq!(count(&form, "F", "Gone"), 0);
        let root = form.node(form.root());
        let kinds: Vec<Kind> = root.children.iter().map(|&c| form.node(c).kind).collect();
        assert_eq!(kinds, [Kind::PageSet, Kind::Field]);
    }

    #[test]
    fn a_reference_to_missing_data_adds_it_with_the_fields_default() {
        let body =
            r#"<field name="X"><bind match="dataRef" ref="$.Target"/><value><text>Default</text></value></field>"#;
        assert_eq!(value(&form(body, "<F/>", None), "F.X").as_deref(), Some("Default"));
        assert_eq!(value(&form(body, "<F><Target>Set</Target></F>", None), "F.X").as_deref(), Some("Set"));
    }

    #[test]
    fn a_subform_bound_by_reference_keeps_its_occur() {
        let body = r#"<subform name="S"><occur min="0" max="3"/><bind match="dataRef" ref="$.Items"/><field name="A"/></subform>"#;
        let none = form(body, "<F/>", None);
        assert_eq!(count(&none, "F", "S"), 0);
        let data = none.data();
        assert!(!data.descendants(data.root()).into_iter().any(|e| data.name(e) == "Items"), "no data added for it");
        let found = form(body, "<F><Items><A>a</A></Items></F>", None);
        assert_eq!(value(&found, "F.S.A").as_deref(), Some("a"));
        let added = form(body, "<F><Items><A>a</A></Items></F>", Some(r#"<subform name="S"/><subform name="S"/>"#));
        let data = added.data();
        let items = data.descendants(data.root()).into_iter().find(|&e| data.name(e) == "Items").unwrap();
        let names: Vec<&str> = data.children(items).map(|e| data.name(e)).collect();
        assert_eq!(names, ["A", "A"], "an added instance binds in the referenced group too");
    }

    #[test]
    fn a_global_field_never_binds_to_the_data_element_itself() {
        let body = r#"<field name="data"><bind match="global"/><value><text>own</text></value></field>"#;
        let form = form(body, "", None);
        let field = form.resolve("F.data").unwrap();
        assert_eq!(form.value(field).as_deref(), Some("own"));
    }

    #[test]
    fn an_empty_record_is_the_root_subforms_data_group() {
        let form = form(r#"<field name="A"/>"#, "<F/>", None);
        let data = form.data();
        let records: Vec<XmlId> = data.children(form.data_root).collect();
        assert_eq!(records.len(), 1, "no second F");
        assert_eq!(data.children(records[0]).map(|e| data.name(e)).collect::<Vec<_>>(), ["A"]);
    }

    #[test]
    fn an_unbound_radio_groups_choice_is_saved_on_its_fields_and_read_back() {
        let template = r#"<template xmlns="http://www.xfa.org/schema/xfa-template/2.8/"><subform name="F"><exclGroup name="G"><bind match="none"/><field name="Yes"><items><text>yes</text></items></field><field name="No"><items><text>no</text></items></field></exclGroup></subform></template>"#;
        let read = |datasets: Option<&[u8]>, state: Option<&[u8]>| {
            Model::read(&Packets { template: template.as_bytes(), datasets, form: state, locale_set: None }).unwrap()
        };
        let mut form = read(None, None);
        let no = form.resolve("F.G.No").unwrap();
        assert!(form.check(no, true));
        let saved = form.saved_packets();
        let text = std::str::from_utf8(&saved.form).unwrap();
        assert!(
            text.contains(r#"<exclGroup name="G"><field name="Yes"><value override="1"/></field><field name="No"><value override="1"><text>no</text></value></field></exclGroup>"#),
            "{text}"
        );
        let again = read(Some(&saved.datasets), Some(&saved.form));
        assert!(again.state_applied());
        assert_eq!(value(&again, "F.G").as_deref(), Some("no"));
    }

    #[test]
    fn instances_the_form_state_takes_away_take_their_data_along() {
        let body = r#"<subform name="S"><occur min="0" initial="1" max="5"/><field name="A"/></subform>"#;
        let mut form = form(body, "<F/>", Some(r#"<instanceManager name="_S"/>"#));
        assert_eq!(count(&form, "F", "S"), 0);
        let data = String::from_utf8(form.datasets()).unwrap();
        assert!(!data.contains("<S"), "no group left of the initial instance: {data}");
        let root = form.root();
        form.add_instance(root, "S").unwrap();
        let data = String::from_utf8(form.datasets()).unwrap();
        assert_eq!(data.matches("<S").count(), 1, "one group for one instance: {data}");
    }

    #[test]
    fn an_unbound_radio_group_takes_the_field_whose_saved_value_is_its_on_value() {
        let body = r#"<exclGroup name="G"><bind match="none"/><field name="A"><items><integer>1</integer><integer>0</integer></items></field><field name="B"><items><integer>2</integer><integer>0</integer></items></field></exclGroup>"#;
        let state = r#"<exclGroup name="G"><field name="A"><value override="1"><integer>0</integer></value></field><field name="B"><value override="1"><integer>2</integer></value></field></exclGroup>"#;
        let form = form(body, "<F/>", Some(state));
        assert_eq!(value(&form, "F.G").as_deref(), Some("2"));
    }

    #[test]
    fn a_buttons_off_value_that_is_anothers_on_value_doesnt_turn_that_one_on() {
        let body = r#"<exclGroup name="G"><bind match="none"/><field name="A"><items><integer>1</integer><integer>2</integer></items></field><field name="B"><items><integer>2</integer><integer>3</integer></items></field></exclGroup>"#;
        let state = r#"<exclGroup name="G"><field name="A"><value override="1"><integer>2</integer></value></field><field name="B"><value override="1"><integer>3</integer></value></field></exclGroup>"#;
        let form = form(body, "<F/>", Some(state));
        assert_eq!(value(&form, "F.G"), None, "both off");
    }

    #[test]
    fn draws_and_unbound_table_rows_save_their_presence_and_instances_in_the_form_state() {
        let body = r#"
            <draw name="Hint"/>
            <draw name="Rule"/>
            <subform name="Head"><draw/><draw/><draw/></subform>
            <subform name="Costs"><bind match="none"/>
                <subform name="Cost"><bind match="none"/><occur min="1" max="5"/>
                    <field name="Kind"><bind match="none"/></field>
                </subform>
            </subform>"#;
        let template = format!(
            r#"<template xmlns="http://www.xfa.org/schema/xfa-template/2.8/"><subform name="F">{body}</subform></template>"#
        );
        let mut model = form(body, "<F/>", None);
        model.set_presence(model.resolve("F.Hint").unwrap(), Presence::Hidden);
        model.set_presence(model.resolve("F.Rule").unwrap(), Presence::Invisible);
        let head = model.resolve("F.Head").unwrap();
        let third = model.node(head).children[2];
        model.set_presence(third, Presence::Hidden);
        let costs = model.resolve("F.Costs").unwrap();
        let cost = model.add_instance(costs, "Cost").unwrap();
        let kind = model.named_children(cost, "Kind")[0];
        model.set_value(kind, Some("Taxi".into()));
        let saved = model.saved_packets();
        let again = Model::read(&Packets {
            template: template.as_bytes(),
            datasets: Some(&saved.datasets),
            form: Some(&saved.form),
            locale_set: None,
        })
        .unwrap();
        assert!(again.state_applied());
        assert_eq!(again.node(again.resolve("F.Hint").unwrap()).presence, Presence::Hidden);
        assert_eq!(again.node(again.resolve("F.Rule").unwrap()).presence, Presence::Invisible);
        let head = again.resolve("F.Head").unwrap();
        let presences: Vec<Presence> = again.node(head).children.iter().map(|&c| again.node(c).presence).collect();
        assert_eq!(presences, [Presence::Visible, Presence::Visible, Presence::Hidden]);
        assert_eq!(again.instances(again.resolve("F.Costs").unwrap(), "Cost").len(), 2);
        assert_eq!(value(&again, "F.Costs.Cost[1].Kind").as_deref(), Some("Taxi"));
    }
}
