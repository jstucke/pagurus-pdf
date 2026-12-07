//! The form's scripts (ADR 0008, spec "Scripts"): its `application/x-javascript` scripts run in
//! Boa, one context per open form, on a minimal XFA object model; its FormCalc scripts (no
//! `contentType`, or `application/x-formcalc`) in [`crate::formcalc`], the subset that parses,
//! at the same places in the same order.
//!
//! - Nodes are proxies: `rawValue`, `formattedValue`, `presence`, `isNull` and `mandatory` (the
//!   writable ones write the form), `parent`, `index`, `name`, `className`, `somExpression`,
//!   `instanceManager`, `resolveNode`, `resolveNodes` and `boundItem`; a child's name, or `_`
//!   and a repeating subform's name (its instance manager), as a property. Writes to looks
//!   (`font`, `border`, `fill`, `color`…) go nowhere.
//! - Instance managers: `count`, `min`, `max`, `occur.min`/`occur.max` (`-1`: no limit),
//!   `addInstance`, `removeInstance`, `moveInstance` and `setInstances`. A new instance's
//!   `initialize` and the moved ones' `indexChange` run after the script that caused them.
//! - `xfa.resolveNode(s)`, `xfa.event` (`newText`, `prevText`, `change`, `target`),
//!   `xfa.form.recalculate`/`execValidate` (the form's problems: see [`Scripts::take_validated`])/
//!   `execCalculate`, `xfa.host.messageBox` and
//!   `app.alert` (collected as [`Message`]s for the view to show), `app.execMenuItem` with
//!   `"AddFileAttachment"` (a [`Request`] for the view; any other item is an error),
//!   `event.target.mailDoc` (a [`Request`] too),
//!   `xfa.host.version`/`name`
//!   ("Acrobat" 11), and no-ops: `xfa.layout.page`/`pageCount` (1), `app.runtimeHighlight`,
//!   `event.target.zoom`.
//! - A script's bare names are searched for from its node, as Reader does (`crate::som`).
//! - Script objects (`<variables><script name="…">`) are globals, defined before any event.
//!
//! A script runs as a function of its node (`this`, and `$`), in a `with` over the node's
//! names. A calculation's value is its last expression's when it's one expression; others
//! must set `this.rawValue`. A script that throws, calls what isn't there or runs past the
//! time limit is stopped; its error goes to stderr with the script's place in the template, and
//! the form stays as the script left it. A stopped endless script takes the context with it:
//! a new one is made, with the script objects defined again.
//!
//! Events: `initialize`, then the calculations, then `docReady` when the form opens
//! ([`Scripts::open`]); `change`, `exit`, `enter`, `click`, `mouseDown`/`mouseUp` as the view
//! sends them ([`Scripts::choose`], [`Scripts::commit`], [`Scripts::check`],
//! [`Scripts::press`], [`Scripts::enter`]), each followed by the calculations, run in template
//! order until nothing changes (whatever their `override`, which is about the reader's typing).
//! Nothing runs on an inactive node, nor on one removed (with its instance, or by an undo).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context as TaskContext, Poll, Waker};
use std::time::{Duration, Instant};

use boa_engine::ast::operations::{lexically_declared_names, var_declared_names};
use boa_engine::ast::scope::Scope as ScopeTree;
use boa_engine::object::builtins::{JsArray, JsProxyBuilder};
use boa_engine::object::{FunctionObjectBuilder, ObjectInitializer};
use boa_engine::parser::Parser;
use boa_engine::property::Attribute;
use boa_engine::{
    Context, Finalize, JsData, JsNativeError, JsObject, JsResult, JsValue, NativeFunction, Script, Source, Trace,
    js_string,
};

use crate::form::{Form, Kind, NodeId, Presence};
use crate::formcalc;
use crate::som::{self, Som};
use crate::xml::{Xml, XmlId};

/// How long one script may run.
const TIME_LIMIT: Duration = Duration::from_secs(2);
/// The work between two checks of the time limit (Boa's cost units).
const BUDGET: u32 = 4096;
/// A backstop for loops in code Boa runs without checking the time (callbacks of built-ins):
/// iterations of one loop.
const LOOP_LIMIT: u64 = 2_000_000;
/// How often the calculations run after a change, at most, until nothing changes.
const CALCULATE_PASSES: usize = 10;
/// The most scripts run for events that scripts cause (new instances, moved ones) after one
/// event.
const PENDING_LIMIT: usize = 1000;
const JAVASCRIPT: &str = "application/x-javascript";
const FORMCALC: &str = "application/x-formcalc";

/// A script's language, by its `contentType`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Language {
    JavaScript,
    FormCalc,
}

impl Language {
    /// Script element `s`'s language; None if it's neither JavaScript nor FormCalc.
    pub(crate) fn of(x: &Xml, s: XmlId) -> Option<Language> {
        match x.attr(s, "contentType") {
            Some(JAVASCRIPT) => Some(Language::JavaScript),
            None | Some(FORMCALC) => Some(Language::FormCalc),
            Some(_) => None,
        }
    }
}

/// A message a script shows (`xfa.host.messageBox`, `app.alert`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Empty if the script gave none.
    pub title: String,
    pub text: String,
}

/// What a script asks the viewer to do once it has run (`app.execMenuItem`,
/// `event.target.mailDoc`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Add file…: ask for a file to attach to the document.
    AddFileAttachment,
    /// Mail the document: a new message in the mail program with a copy of it attached.
    MailDoc(Mail),
}

/// `event.target.mailDoc`'s message. Its `bUI` isn't kept: the reader always sees the message
/// before it's sent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mail {
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub body: String,
}

/// The scripts of one open form, in their own Boa context. Each call takes the form the
/// scripts work on; it must be the form [`Scripts::new`] was made for (or a state of it).
pub struct Scripts {
    context: Context,
    host: Rc<RefCell<Host>>,
    /// Each script compiled, by its element (and whether as a calculation), with the names it
    /// declares (which hide the form's names of theirs).
    compiled: HashMap<(XmlId, bool), (Script, Vec<String>)>,
    /// Each FormCalc script parsed, by its element.
    formcalc: HashMap<XmlId, Result<formcalc::Program, String>>,
    /// The script objects left out: their scripts ran past the time limit.
    left_out: HashSet<XmlId>,
    /// Did the last script run past the time limit (the context is still in it)?
    stopped: bool,
    template: Xml,
    limit: Duration,
    /// `xfa.event`.
    event: JsObject,
}

/// What the object model's functions reach (the context holds it).
#[derive(Default)]
struct Host {
    /// The form, while a call runs.
    form: Option<Form>,
    /// The node of the script running.
    current: Option<NodeId>,
    /// The names the script running declares.
    locals: Vec<String>,
    messages: Vec<Message>,
    requests: Vec<Request>,
    errors: Vec<String>,
    /// Events scripts caused, to run after the script: a node and an activity.
    pending: Vec<(NodeId, &'static str)>,
    /// Each node's proxy, made once.
    nodes: HashMap<NodeId, JsObject>,
    /// What `xfa.event` holds for the scripts run next.
    event: Event,
    /// Did a script call `xfa.form.execValidate`?
    validated: bool,
}

/// An event's `xfa.event`.
#[derive(Default, Clone)]
struct Event {
    /// None: the node of each script run.
    target: Option<NodeId>,
    new_text: String,
    prev_text: String,
}

/// The host, as the context's data.
struct Shared(Rc<RefCell<Host>>);

/// What a proxy stands for.
#[derive(Clone, Trace, Finalize, JsData)]
enum Handle {
    Node(#[unsafe_ignore_trace] NodeId),
    /// The instance manager of the subform named `.1` in node `.0`.
    Manager(#[unsafe_ignore_trace] NodeId, String),
    /// A script's names: the `with` scope.
    Scope,
    /// A look (`font`, `border`…): takes any write, gives itself for any read.
    Sink,
}

/// A manager, as a function's captures.
#[derive(Clone, Trace, Finalize)]
struct ManagerRef(#[unsafe_ignore_trace] NodeId, String);

/// Properties of a node that stand for how it looks, and take writes that change nothing.
const LOOKS: [&str; 16] = [
    "font",
    "border",
    "fill",
    "color",
    "assist",
    "ui",
    "para",
    "margin",
    "caption",
    "edge",
    "corner",
    "items",
    "toolTip",
    "traversal",
    "desc",
    "extras",
];

impl Scripts {
    /// The scripts of `form`, with its script objects defined.
    pub fn new(form: &Form) -> Scripts {
        let mut scripts = Scripts {
            context: Context::default(),
            host: Rc::new(RefCell::new(Host::default())),
            compiled: HashMap::new(),
            formcalc: HashMap::new(),
            left_out: HashSet::new(),
            stopped: false,
            template: form.template().clone(),
            limit: TIME_LIMIT,
            event: JsObject::with_null_proto(),
        };
        scripts.reset();
        scripts
    }

    /// The scripts with time limit `limit` per script run.
    pub fn time_limit(mut self, limit: Duration) -> Scripts {
        self.limit = limit;
        self
    }

    /// The messages scripts showed since the last call, in order.
    pub fn take_messages(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.host.borrow_mut().messages)
    }

    /// What scripts asked the viewer to do since the last call, in order.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.host.borrow_mut().requests)
    }

    /// The errors of scripts stopped since the last call (each also went to stderr), each with
    /// the script's place in the template.
    pub fn take_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.host.borrow_mut().errors)
    }

    /// Did a script call `xfa.form.execValidate` since the last call? The form view then
    /// flags every problem ([`Form::problems`]), as after a save.
    pub fn take_validated(&mut self) -> bool {
        std::mem::take(&mut self.host.borrow_mut().validated)
    }

    /// When `form` opens (after the merge and the form state): every node's `initialize`, the
    /// calculations, then every node's `docReady`.
    pub fn open(&mut self, form: &mut Form) {
        self.with_form(form, |s| {
            s.host.borrow_mut().event = Event::default();
            for n in s.walk() {
                s.event(n, "initialize");
            }
            s.calculate();
            s.host.borrow_mut().event = Event::default();
            // Initialize scripts may have added, removed or hidden some.
            for n in s.walk() {
                s.event(n, "docReady");
            }
        });
    }

    /// Dropdown `id`'s item saved as `saved` chosen (None: emptied): its `change` (if it's
    /// another), with the value still the old one and `xfa.event.newText` the new display item;
    /// then the value, and the calculations.
    pub fn choose(&mut self, form: &mut Form, id: NodeId, saved: Option<String>) {
        if !form.is_attached(id) {
            return;
        }
        let saved = saved.filter(|v| !v.is_empty());
        self.with_form(form, |s| {
            let (old, prev, new) = s.read(|f| {
                let old = f.value(id);
                let new =
                    saved.as_ref().map(|v| f.items(id).into_iter().find(|(_, s)| s == v).map_or(v.clone(), |i| i.0));
                (old, shown(f, id), new)
            });
            if old != saved {
                s.set_event(id, new.as_deref(), prev.as_deref());
                s.event(id, "change");
                s.write(|f| f.set_value(id, saved));
            }
            s.calculate();
        });
    }

    /// Typed field `id` left with `value` (as stored): the value, its `change` if it changed
    /// (`xfa.event.newText` its new text), its `exit`, and the calculations.
    pub fn commit(&mut self, form: &mut Form, id: NodeId, value: Option<String>) {
        if !form.is_attached(id) {
            return;
        }
        self.with_form(form, |s| {
            let prev = s.read(|f| shown(f, id));
            let changed = s.write(|f| f.set_value(id, value));
            let new = s.read(|f| shown(f, id));
            s.set_event(id, new.as_deref(), prev.as_deref());
            if changed {
                s.event(id, "change");
            }
            s.event(id, "exit");
            s.calculate();
        });
    }

    /// Checkbox `id` turned on or off, or radio button `id` on: the value, its `change` (and its
    /// group's) if it changed, its `click`, and the calculations.
    pub fn check(&mut self, form: &mut Form, id: NodeId, on: bool) {
        if !form.is_attached(id) {
            return;
        }
        self.with_form(form, |s| {
            let prev = s.read(|f| shown(f, id));
            if s.write(|f| f.check(id, on)) {
                let new = s.read(|f| shown(f, id));
                s.set_event(id, new.as_deref(), prev.as_deref());
                s.event(id, "change");
                let group = s.read(|f| f.exclusion_group(id));
                if let Some(group) = group {
                    s.event(group, "change");
                }
            }
            let now = s.read(|f| shown(f, id));
            s.set_event(id, now.as_deref(), now.as_deref());
            s.event(id, "click");
            s.calculate();
        });
    }

    /// Button `id` pressed: its `mouseDown`, `mouseUp` and `click`, and the calculations.
    pub fn press(&mut self, form: &mut Form, id: NodeId) {
        if !form.is_attached(id) {
            return;
        }
        self.with_form(form, |s| {
            s.set_event(id, None, None);
            for activity in ["mouseDown", "mouseUp", "click"] {
                s.event(id, activity);
            }
            s.calculate();
        });
    }

    /// Field `id` entered: its `enter`, and the calculations.
    pub fn enter(&mut self, form: &mut Form, id: NodeId) {
        if !form.is_attached(id) {
            return;
        }
        self.with_form(form, |s| {
            s.set_event(id, None, None);
            s.event(id, "enter");
            s.calculate();
        });
    }

    /// Does node `id` have a script for `activity` (`click`…)?
    pub fn has_event(&self, form: &Form, id: NodeId, activity: &str) -> bool {
        form.is_attached(id) && !self.scripts_for(form.node(id).template, activity).is_empty()
    }

    // --- Running ---

    /// A new context, with the object model and the script objects (but those whose scripts
    /// run past the time limit: each is left out, and the context made again).
    fn reset(&mut self) {
        loop {
            let mut context = Context::default();
            context.runtime_limits_mut().set_loop_iteration_limit(LOOP_LIMIT);
            context.insert_data(Shared(self.host.clone()));
            self.event = install(&mut context);
            self.context = context;
            self.compiled.clear();
            self.host.borrow_mut().nodes.clear();
            self.stopped = false;
            if self.define_variables() {
                break;
            }
        }
    }

    /// [`Scripts::reset`] after a script ran past the time limit: what the script objects show
    /// or ask for as they're defined again isn't said twice.
    fn reset_again(&mut self) {
        let (messages, requests) = {
            let host = self.host.borrow();
            (host.messages.len(), host.requests.len())
        };
        self.reset();
        let mut host = self.host.borrow_mut();
        host.messages.truncate(messages);
        host.requests.truncate(requests);
    }

    /// Defines each script object (`<variables><script name="N">`) as global `N`, holding the
    /// functions and variables its script declares. Returns false when one ran past the time
    /// limit (it's left out from now on).
    fn define_variables(&mut self) -> bool {
        let t = &self.template;
        let objects: Vec<(XmlId, String, String)> = t
            .descendants(t.root())
            .into_iter()
            .filter(|&v| t.name(v) == "variables")
            .flat_map(|v| t.children(v).collect::<Vec<_>>())
            .filter(|&s| t.name(s) == "script" && t.attr(s, "contentType") == Some(JAVASCRIPT))
            .filter(|s| !self.left_out.contains(s))
            .filter_map(|s| Some((s, t.attr(s, "name")?.to_string(), t.text(s))))
            .collect();
        for (s, name, source) in objects {
            let path = template_path(&self.template, s);
            let members: Vec<String> = declared(&source, &mut self.context)
                .into_iter()
                .map(|d| format!("{d}: typeof {d} === \"undefined\" ? undefined : {d}"))
                .collect();
            let code = format!(
                "globalThis[{name:?}] = (function() {{\n{source}\nreturn {{ {} }};\n}})();",
                members.join(", ")
            );
            match Script::parse(Source::from_bytes(code.as_bytes()), None, &mut self.context) {
                Ok(script) => {
                    self.evaluate(&script, &path);
                    if self.stopped {
                        self.left_out.insert(s);
                        return false;
                    }
                }
                Err(e) => self.log(&path, &e.to_string()),
            }
        }
        true
    }

    /// Runs `f` with `form` in the host, for the object model to reach.
    fn with_form<R>(&mut self, form: &mut Form, f: impl FnOnce(&mut Scripts) -> R) -> R {
        let owned = std::mem::replace(form, Form::placeholder());
        self.host.borrow_mut().form = Some(owned);
        let result = f(self);
        *form = self.host.borrow_mut().form.take().expect("the form back");
        result
    }

    fn read<R>(&self, f: impl FnOnce(&Form) -> R) -> R {
        f(self.host.borrow().form.as_ref().expect("a form"))
    }

    fn write<R>(&self, f: impl FnOnce(&mut Form) -> R) -> R {
        f(self.host.borrow_mut().form.as_mut().expect("a form"))
    }

    /// Every node in template order, from the root, but those in or under an inactive one.
    fn walk(&self) -> Vec<NodeId> {
        self.read(|f| {
            let mut out = Vec::new();
            let mut stack = vec![f.root()];
            while let Some(n) = stack.pop() {
                if f.node(n).presence == Presence::Inactive {
                    continue;
                }
                out.push(n);
                stack.extend(f.node(n).children.iter().rev());
            }
            out
        })
    }

    /// Is node `id` gone (removed with an instance) or it or a container of it inactive?
    fn inactive(&self, id: NodeId) -> bool {
        self.read(|f| {
            if !f.is_attached(id) {
                return true;
            }
            let mut at = Some(id);
            while let Some(n) = at {
                if f.node(n).presence == Presence::Inactive {
                    return true;
                }
                at = f.node(n).parent;
            }
            false
        })
    }

    /// The scripts of template element `t`'s events for `activity`.
    fn scripts_for(&self, t: XmlId, activity: &str) -> Vec<XmlId> {
        let x = &self.template;
        x.children(t)
            .filter(|&e| x.name(e) == "event" && x.attr(e, "activity") == Some(activity))
            .filter_map(|e| x.child(e, "script"))
            .filter(|&s| Language::of(x, s).is_some())
            .collect()
    }

    /// Runs node `id`'s scripts for `activity`, then the events they caused.
    fn event(&mut self, id: NodeId, activity: &'static str) {
        self.run_event(id, activity);
        self.run_pending();
    }

    /// Runs the events scripts caused (new instances' `initialize`, moved ones' `indexChange`),
    /// and those they cause.
    fn run_pending(&mut self) {
        let mut runs = 0;
        loop {
            let next = {
                let mut host = self.host.borrow_mut();
                if host.pending.is_empty() { None } else { Some(host.pending.remove(0)) }
            };
            let Some((node, activity)) = next else { break };
            runs += 1;
            if runs > PENDING_LIMIT {
                self.host.borrow_mut().pending.clear();
                break;
            }
            let event = std::mem::take(&mut self.host.borrow_mut().event);
            self.run_event(node, activity);
            self.host.borrow_mut().event = event;
        }
    }

    fn run_event(&mut self, id: NodeId, activity: &'static str) {
        if self.inactive(id) {
            return;
        }
        let t = self.read(|f| f.node(id).template);
        for script in self.scripts_for(t, activity) {
            if Language::of(&self.template, script) == Some(Language::FormCalc) {
                self.run_formcalc(id, script);
            } else {
                self.run(id, script, false);
            }
        }
    }

    /// The calculations, in template order, until nothing changes: each field's calculate
    /// script, its value the script's when it gives one.
    fn calculate(&mut self) {
        self.host.borrow_mut().event = Event::default();
        for _ in 0..CALCULATE_PASSES {
            let before = self.read(Form::revision);
            for n in self.walk() {
                // An earlier calculation may have removed it.
                if self.inactive(n) {
                    continue;
                }
                let t = self.read(|f| f.node(n).template);
                let x = &self.template;
                // `override` is about what the reader may type over the value: it runs anyway.
                let Some(calculate) = x.child(t, "calculate") else { continue };
                let Some(script) = x.child(calculate, "script") else { continue };
                let value = match Language::of(x, script) {
                    Some(Language::JavaScript) => {
                        let result = self.run(n, script, true);
                        self.run_pending();
                        let Some(result) = result.filter(|r| !r.is_undefined()) else { continue };
                        match value_of(&result, &mut self.context) {
                            Ok(v) => v,
                            Err(e) => {
                                self.log(&template_path(&self.template, script), &e.to_string());
                                continue;
                            }
                        }
                    }
                    // Its last expression's value; an assignment's is what it assigned.
                    Some(Language::FormCalc) => match self.run_formcalc(n, script) {
                        Some(v) => v.into_text(),
                        None => continue,
                    },
                    None => continue,
                };
                let settable =
                    self.read(|f| f.is_attached(n) && matches!(f.node(n).kind, Kind::Field | Kind::ExclGroup));
                if settable {
                    self.write(|f| set_raw_value(f, n, value));
                }
            }
            if self.read(Form::revision) == before {
                break;
            }
        }
    }

    /// Runs script `script` on node `id` (as a calculation: giving its value); None if it was
    /// stopped.
    fn run(&mut self, id: NodeId, script: XmlId, calculation: bool) -> Option<JsValue> {
        let path = template_path(&self.template, script);
        let (compiled, locals) = match self.compiled.get(&(script, calculation)) {
            Some(c) => c.clone(),
            None => {
                let source = self.template.text(script);
                let parsed = match calculation {
                    // One expression gives the calculation's value; anything else must set it.
                    true => self.compile(&expression_wrapper(&source)).or_else(|_| self.compile(&wrapper(&source))),
                    false => self.compile(&wrapper(&source)),
                };
                match parsed {
                    Ok(c) => {
                        let entry = (c, declared(&source, &mut self.context));
                        self.compiled.insert((script, calculation), entry.clone());
                        entry
                    }
                    Err(e) => {
                        self.log(&path, &e);
                        return None;
                    }
                }
            }
        };
        {
            let mut host = self.host.borrow_mut();
            host.current = Some(id);
            host.locals = locals;
        }
        let this = node_value(id, &mut self.context);
        let global = self.context.global_object();
        if let Err(e) = global.set(js_string!("__xfaThis"), this, false, &mut self.context) {
            self.log(&path, &e.to_string());
            return None;
        }
        self.apply_event(id);
        let result = self.evaluate(&compiled, &path);
        if self.stopped {
            self.reset_again();
        }
        result
    }

    /// Runs FormCalc script `script` on node `id`: its value, None if it has none or failed
    /// (its error logged).
    fn run_formcalc(&mut self, id: NodeId, script: XmlId) -> Option<formcalc::Value> {
        let program =
            self.formcalc.entry(script).or_insert_with(|| formcalc::parse(&self.template.text(script))).clone();
        let outcome = program.and_then(|p| self.write(|f| p.run(f, id)));
        match outcome {
            Ok(value) => value,
            Err(e) => {
                self.log(&template_path(&self.template, script), &e);
                None
            }
        }
    }

    fn compile(&mut self, code: &str) -> Result<Script, String> {
        Script::parse(Source::from_bytes(code.as_bytes()), None, &mut self.context).map_err(|e| e.to_string())
    }

    /// Evaluates `script` within the time limit; None, with its error logged under `path`, if
    /// it was stopped.
    fn evaluate(&mut self, script: &Script, path: &str) -> Option<JsValue> {
        let deadline = Instant::now() + self.limit;
        let outcome = finish(script.evaluate_async_with_budget(&mut self.context, BUDGET), deadline);
        match outcome {
            Some(Ok(value)) => Some(value),
            Some(Err(e)) => {
                let message = e.to_string();
                self.log(path, &message);
                None
            }
            None => {
                self.log(path, &format!("stopped after {} ms", self.limit.as_millis()));
                // The context is still in the stopped script: the caller makes a new one.
                self.stopped = true;
                None
            }
        }
    }

    fn log(&self, path: &str, message: &str) {
        eprintln!("form script {path}: {message}");
        self.host.borrow_mut().errors.push(format!("{path}: {message}"));
    }

    /// Sets what `xfa.event` holds for an event on node `id`.
    fn set_event(&mut self, id: NodeId, new_text: Option<&str>, prev_text: Option<&str>) {
        self.host.borrow_mut().event = Event {
            target: Some(id),
            new_text: new_text.unwrap_or_default().into(),
            prev_text: prev_text.unwrap_or_default().into(),
        };
    }

    /// Fills `xfa.event` (which a new context makes anew) for a script on node `id`.
    fn apply_event(&mut self, id: NodeId) {
        let event = self.host.borrow().event.clone();
        let target = node_value(event.target.unwrap_or(id), &mut self.context);
        let text = |t: &str| JsValue::from(js_string!(t));
        let entries = [
            ("newText", text(&event.new_text)),
            ("prevText", text(&event.prev_text)),
            ("change", text(&event.new_text)),
            ("target", target),
        ];
        for (name, value) in entries {
            // A plain object: setting a property can't fail.
            let _ = self.event.set(js_string!(name), value, false, &mut self.context);
        }
    }
}

/// Polls `future` until it's done or `deadline` passes (None).
fn finish<F: Future>(future: F, deadline: Instant) -> Option<F::Output> {
    let mut future = pin!(future);
    let mut cx = TaskContext::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
            return Some(output);
        }
        if Instant::now() > deadline {
            return None;
        }
    }
}

/// A script's source as a function of its node, called as the node's method: `.call()` is a
/// built-in, and Boa runs what a built-in calls without the time limit's checks.
fn wrapper(source: &str) -> String {
    format!("__xfaThis.__xfaRun = function($) {{ with (__xfaScope) {{\n{source}\n}} }};\n__xfaThis.__xfaRun(__xfaThis)")
}

/// A one-expression calculation's source as a function of its node giving its value (it
/// doesn't parse if the source is more than an expression).
fn expression_wrapper(source: &str) -> String {
    let expression = source.trim().trim_end_matches(';');
    format!(
        "__xfaThis.__xfaRun = function($) {{ with (__xfaScope) {{ return (\n{expression}\n); }} }};\n__xfaThis.__xfaRun(__xfaThis)"
    )
}

/// The names a script declares at its top level (`function f`, `var v`, `let`, `const`), as
/// the parser reads them; none if it doesn't parse.
fn declared(source: &str, ctx: &mut Context) -> Vec<String> {
    let mut parser = Parser::new(Source::from_bytes(source.as_bytes()));
    let Ok(script) = parser.parse_script(&ScopeTree::new_global(), ctx.interner_mut()) else { return Vec::new() };
    let mut names: Vec<_> = var_declared_names(&script).into_iter().collect();
    names.extend(lexically_declared_names(&script));
    let interner = ctx.interner();
    let mut out: Vec<String> = names.into_iter().map(|n| interner.resolve_expect(n).to_string()).collect();
    out.sort();
    out.dedup();
    out
}

/// Template element `e`'s place: its containers' names (`#` and the element's name for an
/// unnamed one) joined by dots, from the root subform, `e` last.
fn template_path(t: &Xml, e: XmlId) -> String {
    let mut steps = Vec::new();
    let mut at = Some(e);
    while let Some(n) = at {
        if t.parent(n).is_none() {
            break;
        }
        steps.push(t.attr(n, "name").map_or_else(|| format!("#{}", t.name(n)), str::to_string));
        at = t.parent(n);
    }
    steps.reverse();
    steps.join(".")
}

// --- The object model ---

fn host(ctx: &Context) -> Rc<RefCell<Host>> {
    ctx.get_data::<Shared>().expect("the host").0.clone()
}

/// Runs `f` on the host's form; a TypeError if there is none (a script object's top level).
fn with_form<R>(ctx: &Context, f: impl FnOnce(&mut Form, Option<NodeId>) -> R) -> JsResult<R> {
    let host = host(ctx);
    let mut host = host.borrow_mut();
    let current = host.current;
    match host.form.as_mut() {
        Some(form) => Ok(f(form, current)),
        None => Err(JsNativeError::typ().with_message("no form").into()),
    }
}

/// Runs `f` on the host's form if node `id` is in it; a TypeError if it's gone (removed, or
/// undone) or there's no form.
fn with_node<R>(ctx: &Context, id: NodeId, f: impl FnOnce(&mut Form) -> R) -> JsResult<R> {
    with_form(ctx, |form, _| form.is_attached(id).then(|| f(form)))?
        .ok_or_else(|| JsNativeError::typ().with_message("the node is gone").into())
}

/// Queues `activity` on `nodes`, to run after the script.
fn queue(ctx: &Context, nodes: impl IntoIterator<Item = NodeId>, activity: &'static str) {
    host(ctx).borrow_mut().pending.extend(nodes.into_iter().map(|n| (n, activity)));
}

/// Installs `xfa`, `app`, `event` and the scope proxy; returns `xfa.event`.
fn install(ctx: &mut Context) -> JsObject {
    let f = |p: fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>| NativeFunction::from_fn_ptr(p);
    let event = ObjectInitializer::new(ctx).build();
    let form = ObjectInitializer::new(ctx)
        .function(f(nothing), js_string!("recalculate"), 1)
        .function(f(exec_validate), js_string!("execValidate"), 0)
        .function(f(nothing), js_string!("execCalculate"), 0)
        .function(f(nothing), js_string!("execInitialize"), 0)
        .function(f(xfa_resolve_node), js_string!("resolveNode"), 1)
        .function(f(xfa_resolve_nodes), js_string!("resolveNodes"), 1)
        .build();
    let host = ObjectInitializer::new(ctx)
        .function(f(message_box), js_string!("messageBox"), 4)
        .function(f(nothing), js_string!("setFocus"), 1)
        .function(f(nothing), js_string!("beep"), 0)
        .property(js_string!("version"), 11, Attribute::all())
        .property(js_string!("name"), js_string!("Acrobat"), Attribute::all())
        .property(js_string!("appType"), js_string!("Reader"), Attribute::all())
        .property(js_string!("numPages"), 1, Attribute::all())
        .build();
    let layout = ObjectInitializer::new(ctx)
        .function(f(one), js_string!("page"), 1)
        .function(f(one), js_string!("pageCount"), 0)
        .function(f(zero), js_string!("absPage"), 1)
        .function(f(one), js_string!("absPageCount"), 0)
        .function(f(nothing), js_string!("relayout"), 0)
        .build();
    let xfa = ObjectInitializer::new(ctx)
        .function(f(xfa_resolve_node), js_string!("resolveNode"), 1)
        .function(f(xfa_resolve_nodes), js_string!("resolveNodes"), 1)
        .property(js_string!("event"), event.clone(), Attribute::all())
        .property(js_string!("form"), form, Attribute::all())
        .property(js_string!("host"), host, Attribute::all())
        .property(js_string!("layout"), layout, Attribute::all())
        .build();
    let app = ObjectInitializer::new(ctx)
        .function(f(alert), js_string!("alert"), 1)
        .function(f(exec_menu_item), js_string!("execMenuItem"), 1)
        .property(js_string!("runtimeHighlight"), false, Attribute::all())
        .property(js_string!("viewerVersion"), 11, Attribute::all())
        .build();
    let target = ObjectInitializer::new(ctx)
        .property(js_string!("zoom"), 100, Attribute::all())
        .function(f(mail_doc), js_string!("mailDoc"), 6)
        .build();
    let acro_event = ObjectInitializer::new(ctx).property(js_string!("target"), target, Attribute::all()).build();
    let scope = proxy(Handle::Scope, ctx);
    let globals: [(&str, JsValue); 5] = [
        ("xfa", xfa.into()),
        ("app", app.into()),
        ("event", acro_event.into()),
        ("__xfaScope", scope.into()),
        ("__xfaThis", JsValue::undefined()),
    ];
    for (name, value) in globals {
        ctx.register_global_property(js_string!(name), value, Attribute::all()).expect("a new global");
    }
    event
}

fn nothing(_: &JsValue, _: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    Ok(JsValue::undefined())
}

/// `xfa.form.execValidate()`: whether the form has no problems ([`Form::problems`]); the form
/// view is asked to flag them.
fn exec_validate(_: &JsValue, _: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let valid = with_form(ctx, |form, _| form.problems().is_empty())?;
    host(ctx).borrow_mut().validated = true;
    Ok(JsValue::from(valid))
}

fn one(_: &JsValue, _: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    Ok(JsValue::from(1))
}

fn zero(_: &JsValue, _: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    Ok(JsValue::from(0))
}

/// Argument `i` as text, empty if it's not there.
fn text_arg(args: &[JsValue], i: usize, ctx: &mut Context) -> JsResult<String> {
    match args.get(i) {
        Some(v) if !v.is_null_or_undefined() => Ok(v.to_string(ctx)?.to_std_string_escaped()),
        _ => Ok(String::new()),
    }
}

/// Argument `i` as a count (0 if it's not there or below 0).
fn count_arg(args: &[JsValue], i: usize, ctx: &mut Context) -> JsResult<usize> {
    Ok(index_arg(args, i, ctx)?.unwrap_or(0))
}

/// Argument `i` as an index (0 if it's not there); None if it's below 0 or no number.
fn index_arg(args: &[JsValue], i: usize, ctx: &mut Context) -> JsResult<Option<usize>> {
    let n = args.get(i).map(|v| v.to_number(ctx)).transpose()?.unwrap_or(0.0);
    Ok((n.is_finite() && n >= 0.0).then_some(n as usize))
}

fn message_box(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let text = text_arg(args, 0, ctx)?;
    let title = text_arg(args, 1, ctx)?;
    host(ctx).borrow_mut().messages.push(Message { title, text });
    Ok(JsValue::from(1))
}

/// `app.alert(text, icon, type, title)`, or with one object holding `cMsg` and `cTitle`.
fn alert(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let (text, title) = match args.first().and_then(JsValue::as_object) {
        Some(o) => {
            let get = |key: &str, ctx: &mut Context| -> JsResult<String> {
                let v = o.get(js_string!(key), ctx)?;
                Ok(if v.is_null_or_undefined() { String::new() } else { v.to_string(ctx)?.to_std_string_escaped() })
            };
            (get("cMsg", ctx)?, get("cTitle", ctx)?)
        }
        None => (text_arg(args, 0, ctx)?, text_arg(args, 3, ctx)?),
    };
    host(ctx).borrow_mut().messages.push(Message { title, text });
    Ok(JsValue::from(1))
}

/// `app.execMenuItem(name)`: `"AddFileAttachment"` is a [`Request`]; any other item, an error.
fn exec_menu_item(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let name = text_arg(args, 0, ctx)?;
    let request = match name.as_str() {
        "AddFileAttachment" => Request::AddFileAttachment,
        _ => return Err(JsNativeError::typ().with_message(format!("no menu item {name:?}")).into()),
    };
    host(ctx).borrow_mut().requests.push(request);
    Ok(JsValue::undefined())
}

/// `event.target.mailDoc(bUI, cTo, cCc, cBcc, cSubject, cMsg)`, or with one object holding those
/// names: a [`Request::MailDoc`]. The address lists are split at `;` and `,`.
fn mail_doc(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    const NAMES: [&str; 5] = ["cTo", "cCc", "cBcc", "cSubject", "cMsg"];
    let mut texts = Vec::with_capacity(NAMES.len());
    // Named parameters come as the one argument (`bUI` may be an object too).
    match args.first().and_then(JsValue::as_object).filter(|_| args.len() == 1) {
        Some(o) => {
            for name in NAMES {
                let v = o.get(js_string!(name), ctx)?;
                texts.push(text_arg(&[v], 0, ctx)?);
            }
        }
        None => {
            for i in 1..=NAMES.len() {
                texts.push(text_arg(args, i, ctx)?);
            }
        }
    }
    let list = |t: &str| t.split([';', ',']).map(str::trim).filter(|a| !a.is_empty()).map(String::from).collect();
    let mail = Mail {
        to: list(&texts[0]),
        cc: list(&texts[1]),
        bcc: list(&texts[2]),
        subject: std::mem::take(&mut texts[3]),
        body: std::mem::take(&mut texts[4]),
    };
    host(ctx).borrow_mut().requests.push(Request::MailDoc(mail));
    Ok(JsValue::undefined())
}

/// A proxy for `handle`.
fn proxy(handle: Handle, ctx: &mut Context) -> JsObject {
    let prototype = ctx.intrinsics().constructors().object().prototype();
    let target = JsObject::from_proto_and_data(prototype, handle);
    JsProxyBuilder::new(target).get(trap_get).set(trap_set).has(trap_has).build(ctx).expect("a proxy").into()
}

/// Node `id`'s proxy.
fn node_value(id: NodeId, ctx: &mut Context) -> JsValue {
    let host = host(ctx);
    if let Some(p) = host.borrow().nodes.get(&id) {
        return p.clone().into();
    }
    let p = proxy(Handle::Node(id), ctx);
    host.borrow_mut().nodes.insert(id, p.clone());
    p.into()
}

fn som_value(som: Som, ctx: &mut Context) -> JsValue {
    match som {
        Som::Node(n) => node_value(n, ctx),
        Som::Manager(p, name) => proxy(Handle::Manager(p, name), ctx).into(),
    }
}

/// What `reference` names from `from` (else from the script's node): the first, or all as an
/// array with `item(i)`.
fn resolve_value(from: Option<NodeId>, args: &[JsValue], all: bool, ctx: &mut Context) -> JsResult<JsValue> {
    let reference = text_arg(args, 0, ctx)?;
    let found = with_form(ctx, |form, current| {
        from.or(current).filter(|&n| form.is_attached(n)).map(|n| som::resolve(form, n, &reference))
    })?
    .ok_or_else(|| JsNativeError::typ().with_message("the node is gone"))?;
    if !all {
        return Ok(found.into_iter().next().map_or_else(JsValue::null, |s| som_value(s, ctx)));
    }
    let values: Vec<JsValue> = found.into_iter().map(|s| som_value(s, ctx)).collect();
    let array = JsArray::from_iter(values, ctx);
    let item = function(NativeFunction::from_fn_ptr(item), "item", 1, ctx);
    array.set(js_string!("item"), item, false, ctx)?;
    Ok(array.into())
}

/// `list.item(i)`.
fn item(this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    match (index_arg(args, 0, ctx)?, this.as_object()) {
        (Some(i), Some(o)) => o.get(i, ctx),
        _ => Ok(JsValue::undefined()),
    }
}

fn xfa_resolve_node(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    resolve_value(None, args, false, ctx)
}

fn xfa_resolve_nodes(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    resolve_value(None, args, true, ctx)
}

fn function(f: NativeFunction, name: &str, length: usize, ctx: &mut Context) -> JsValue {
    FunctionObjectBuilder::new(ctx.realm(), f).name(js_string!(name)).length(length).build().into()
}

/// A trap's target's handle and the property key it's asked about (None for a symbol).
fn trap_args(args: &[JsValue]) -> JsResult<(JsObject, Handle, Option<String>)> {
    let target = args.first().and_then(JsValue::as_object).ok_or_else(JsNativeError::typ)?;
    let handle = target.downcast_ref::<Handle>().map(|h| h.clone()).ok_or_else(JsNativeError::typ)?;
    let key = args.get(1).and_then(JsValue::as_string).map(|s| s.to_std_string_escaped());
    Ok((target, handle, key))
}

fn trap_get(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let (target, handle, key) = trap_args(args)?;
    let Some(key) = key else { return Ok(JsValue::undefined()) };
    if target.has_own_property(js_string!(key.as_str()), ctx)? {
        return target.get(js_string!(key.as_str()), ctx);
    }
    let found = match handle {
        Handle::Node(id) => node_get(id, &key, ctx)?,
        Handle::Manager(parent, ref name) => manager_get(parent, name.clone(), &key, ctx)?,
        Handle::Scope => {
            let found = with_form(ctx, |form, current| current.and_then(|c| som::name(form, c, &key)))?;
            return Ok(found.map_or_else(JsValue::undefined, |s| som_value(s, ctx)));
        }
        // The proxy itself, for chains (`font.fill.color.value`).
        Handle::Sink => return Ok(args.get(2).cloned().unwrap_or_default()),
    };
    // What objects have (`toString`, `valueOf`…).
    if found.is_undefined() { target.get(js_string!(key.as_str()), ctx) } else { Ok(found) }
}

fn trap_set(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let (target, handle, key) = trap_args(args)?;
    let value = args.get(2).cloned().unwrap_or_default();
    let Some(key) = key else { return Ok(JsValue::from(true)) };
    match handle {
        Handle::Node(id) => match key.as_str() {
            "rawValue" => {
                let value = value_of(&value, ctx)?;
                with_node(ctx, id, |form| set_raw_value(form, id, value))?;
            }
            "presence" => {
                let presence = value.to_string(ctx)?.to_std_string_escaped();
                if matches!(presence.as_str(), "visible" | "invisible" | "hidden" | "inactive") {
                    with_node(ctx, id, |form| form.set_presence(id, Presence::parse(Some(&presence))))?;
                }
            }
            "mandatory" => {
                let mandatory = value.to_string(ctx)?.to_std_string_escaped();
                if matches!(mandatory.as_str(), "disabled" | "warning" | "error") {
                    with_node(ctx, id, |form| form.set_mandatory(id, &mandatory))?;
                }
            }
            k if LOOKS.contains(&k) => {}
            _ => {
                target.set(js_string!(key.as_str()), value, false, ctx)?;
            }
        },
        Handle::Manager(..) | Handle::Scope | Handle::Sink => {}
    }
    Ok(JsValue::from(true))
}

fn trap_has(_: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let (target, handle, key) = trap_args(args)?;
    let Some(key) = key else { return Ok(JsValue::from(false)) };
    let has = match handle {
        Handle::Scope => {
            let local = host(ctx).borrow().locals.contains(&key);
            if local || ctx.global_object().has_property(js_string!(key.as_str()), ctx)? {
                false
            } else {
                with_form(ctx, |form, current| current.and_then(|c| som::name(form, c, &key)).is_some())?
            }
        }
        _ => target.has_property(js_string!(key.as_str()), ctx)?,
    };
    Ok(JsValue::from(has))
}

/// A value a script gives as a field's: None for null, undefined or empty.
fn value_of(value: &JsValue, ctx: &mut Context) -> JsResult<Option<String>> {
    if value.is_null_or_undefined() {
        return Ok(None);
    }
    Ok(Some(value.to_string(ctx)?.to_std_string_escaped()).filter(|v| !v.is_empty()))
}

/// The exclusion group radio button `id` is in, with the value it stands for there.
fn radio(form: &Form, id: NodeId) -> Option<(NodeId, String)> {
    let group = form.exclusion_group(id)?;
    let on = form.items(id).into_iter().next().map_or_else(|| "1".into(), |(_, saved)| saved);
    Some((group, on))
}

/// Node `id`'s value as scripts see it: a radio button's is its group's when that's the one it
/// stands for, else null.
pub(crate) fn raw_value(form: &Form, id: NodeId) -> Option<String> {
    match radio(form, id) {
        Some((group, on)) => form.value(group).filter(|v| *v == on),
        None => form.value(id),
    }
}

/// What node `id` shows for its value, a radio button's as [`raw_value`].
fn shown(form: &Form, id: NodeId) -> Option<String> {
    if radio(form, id).is_some() { raw_value(form, id) } else { form.formatted_value(id) }
}

/// Sets node `id`'s value as a script does: a radio button's sets its group's to the value it
/// stands for (if it's that), or empties it (if it was).
pub(crate) fn set_raw_value(form: &mut Form, id: NodeId, value: Option<String>) -> bool {
    match radio(form, id) {
        Some((group, on)) if value.as_deref() == Some(on.as_str()) => form.set_value(group, value),
        Some((group, on)) if form.value(group).as_deref() == Some(on.as_str()) => form.set_value(group, None),
        Some(_) => false,
        None => form.set_value(id, value),
    }
}

/// What a node property gives, read under the form's borrow.
enum Read {
    Value(JsValue),
    Text(String),
    Node(Option<NodeId>),
    Manager(NodeId, String),
    Method(fn(NodeId, &[JsValue], &mut Context) -> JsResult<JsValue>, &'static str),
    Sink,
}

fn node_get(id: NodeId, key: &str, ctx: &mut Context) -> JsResult<JsValue> {
    let read = with_node(ctx, id, |form| {
        let node = form.node(id);
        Some(match key {
            "rawValue" => match raw_value(form, id) {
                None => Read::Value(JsValue::null()),
                Some(v) => match v.trim().parse::<f64>() {
                    Ok(n) if form.is_numeric(id) => Read::Value(JsValue::from(n)),
                    _ => Read::Text(v),
                },
            },
            "formattedValue" => Read::Text(shown(form, id).unwrap_or_default()),
            "isNull" => Read::Value(JsValue::from(raw_value(form, id).is_none())),
            "presence" => Read::Text(node.presence.as_str().into()),
            "mandatory" => Read::Text(form.mandatory(id).into()),
            "name" => Read::Text(node.name.clone().unwrap_or_default()),
            "className" => Read::Text(node.kind.element().into()),
            "index" => Read::Value(JsValue::from(form.index(id) as u32)),
            "parent" => Read::Node(node.parent),
            "somExpression" => Read::Text(som_expression(form, id)),
            "instanceManager" => match (&node.name, node.parent) {
                (Some(name), Some(parent)) if node.kind == Kind::Subform => Read::Manager(parent, name.clone()),
                _ => return None,
            },
            "resolveNode" => Read::Method(|id, args, ctx| resolve_value(Some(id), args, false, ctx), "resolveNode"),
            "resolveNodes" => Read::Method(|id, args, ctx| resolve_value(Some(id), args, true, ctx), "resolveNodes"),
            "boundItem" => Read::Method(bound_item, "boundItem"),
            k if LOOKS.contains(&k) => Read::Sink,
            // A child named so (`_1`) comes before a manager.
            k => match (form.named_children(id, k).first(), k.strip_prefix('_').filter(|n| !n.is_empty())) {
                (Some(&child), _) => Read::Node(Some(child)),
                (None, Some(name)) => Read::Manager(form.instance_parent(id, name)?, name.into()),
                (None, None) => return None,
            },
        })
    })?;
    Ok(match read {
        None => JsValue::undefined(),
        Some(Read::Value(v)) => v,
        Some(Read::Text(t)) => JsValue::from(js_string!(t)),
        Some(Read::Node(n)) => n.map_or_else(JsValue::null, |n| node_value(n, ctx)),
        Some(Read::Manager(p, name)) => proxy(Handle::Manager(p, name), ctx).into(),
        Some(Read::Method(m, name)) => {
            let f = NativeFunction::from_copy_closure_with_captures(
                move |_, args, captured: &NodeRef, ctx| m(captured.0, args, ctx),
                NodeRef(id),
            );
            function(f, name, 1, ctx)
        }
        Some(Read::Sink) => proxy(Handle::Sink, ctx).into(),
    })
}

/// A node, as a function's captures.
#[derive(Clone, Trace, Finalize)]
struct NodeRef(#[unsafe_ignore_trace] NodeId);

/// `node.boundItem(display)`: the saved item of a list's display item (the display item if
/// there's none).
fn bound_item(id: NodeId, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let display = text_arg(args, 0, ctx)?;
    let saved = with_node(ctx, id, |form| {
        form.items(id).into_iter().find(|(d, _)| *d == display).map_or(display.clone(), |(_, s)| s)
    })?;
    Ok(JsValue::from(js_string!(saved)))
}

/// Node `id`'s full reference: `xfa[0].form[0].` and each container's name and index.
fn som_expression(form: &Form, id: NodeId) -> String {
    let mut steps = Vec::new();
    let mut at = Some(id);
    while let Some(n) = at {
        let node = form.node(n);
        let name = node.name.clone().unwrap_or_else(|| format!("#{}", node.kind.element()));
        steps.push(format!("{name}[{}]", form.index(n)));
        at = node.parent;
    }
    steps.reverse();
    format!("xfa[0].form[0].{}", steps.join("."))
}

fn manager_get(parent: NodeId, name: String, key: &str, ctx: &mut Context) -> JsResult<JsValue> {
    let (count, min, max) = with_node(ctx, parent, |form| {
        let (min, max) = form.occur(parent, &name).unwrap_or((0, None));
        (form.instances(parent, &name).len(), min, max)
    })?;
    let max = max.map_or(-1.0, |m| m as f64);
    let method = |f: fn(&ManagerRef, &[JsValue], &mut Context) -> JsResult<JsValue>, n: &str, ctx: &mut Context| {
        let captured = ManagerRef(parent, name.clone());
        let f = NativeFunction::from_copy_closure_with_captures(
            move |_, args, m: &ManagerRef, ctx| f(m, args, ctx),
            captured,
        );
        function(f, n, 1, ctx)
    };
    Ok(match key {
        "count" => JsValue::from(count as u32),
        "min" => JsValue::from(min as u32),
        "max" => JsValue::from(max),
        "name" => JsValue::from(js_string!(format!("_{name}"))),
        "occur" => ObjectInitializer::new(ctx)
            .property(js_string!("min"), min as u32, Attribute::all())
            .property(js_string!("max"), max, Attribute::all())
            .property(js_string!("initial"), min as u32, Attribute::all())
            .build()
            .into(),
        "addInstance" => method(add_instance, "addInstance", ctx),
        "removeInstance" => method(remove_instance, "removeInstance", ctx),
        "moveInstance" => method(move_instance, "moveInstance", ctx),
        "setInstances" => method(set_instances, "setInstances", ctx),
        _ => JsValue::undefined(),
    })
}

/// `_Name.addInstance()`: the new instance (null at the limit), whose nodes then initialize.
fn add_instance(m: &ManagerRef, _: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let added = with_node(ctx, m.0, |form| {
        let added = form.add_instance(m.0, &m.1)?;
        Some((added, descendants(form, added)))
    })?;
    let Some((added, nodes)) = added else { return Ok(JsValue::null()) };
    queue(ctx, nodes, "initialize");
    Ok(node_value(added, ctx))
}

/// `_Name.removeInstance(i)`; the instances after it change their index.
fn remove_instance(m: &ManagerRef, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(index) = index_arg(args, 0, ctx)? else { return Ok(JsValue::undefined()) };
    let moved = with_node(ctx, m.0, |form| {
        if form.remove_instance(m.0, &m.1, index) { form.instances(m.0, &m.1).split_off(index) } else { Vec::new() }
    })?;
    queue(ctx, moved, "indexChange");
    Ok(JsValue::undefined())
}

/// `_Name.moveInstance(from, to)`; the instances between change their index.
fn move_instance(m: &ManagerRef, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let (Some(from), Some(to)) = (index_arg(args, 0, ctx)?, index_arg(args, 1, ctx)?) else {
        return Ok(JsValue::undefined());
    };
    let moved = with_node(ctx, m.0, |form| {
        if !form.move_instance(m.0, &m.1, from, to) {
            return Vec::new();
        }
        let instances = form.instances(m.0, &m.1);
        instances[from.min(to)..=from.max(to)].to_vec()
    })?;
    queue(ctx, moved, "indexChange");
    Ok(JsValue::undefined())
}

/// `_Name.setInstances(n)`; new instances initialize.
fn set_instances(m: &ManagerRef, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let count = count_arg(args, 0, ctx)?;
    let added = with_node(ctx, m.0, |form| {
        let before = form.instances(m.0, &m.1);
        form.set_instance_count(m.0, &m.1, count);
        let after = form.instances(m.0, &m.1);
        after.into_iter().filter(|i| !before.contains(i)).flat_map(|i| descendants(form, i)).collect::<Vec<_>>()
    })?;
    queue(ctx, added, "initialize");
    Ok(JsValue::undefined())
}

/// `id` and every node under it, in order.
fn descendants(form: &Form, id: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![id];
    while let Some(n) = stack.pop() {
        out.push(n);
        stack.extend(form.node(n).children.iter().rev());
    }
    out
}
