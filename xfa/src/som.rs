//! Scripting object model references (SOM, as scripts write them: `Tabelle1._Zeile1`,
//! `Formular1.#subform.Feld[2]`, `$`), resolved on the merged form.
//!
//! A reference is steps joined by dots. A step is a name, `#` and a class (`#subform`: any
//! child of that kind, named or not), or `_` and a name (the instance manager of the subform
//! of that name, unless a child has that whole name, as `_1`), each with an optional `[n]`
//! (the n-th, from 0) or `[*]` (all). `$` is the node the script runs on; `xfa.form.` (or
//! `$form.`) starts at the root.
//!
//! The first step of a reference that doesn't start so is searched for as Reader does: among
//! the children of the script's node, then of its parent and so on up, also matching each such
//! ancestor's own name when the step has no index. Names look through unnamed subforms ([`Model::named_children`]).

use crate::form::{Model, NodeId};

/// What a reference names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Som {
    Node(NodeId),
    /// The instance manager of the subform named `.1` whose instances `.0` holds.
    Manager(NodeId, String),
}

/// What a step picks of the matches.
#[derive(Clone, Copy)]
enum Index {
    /// No index written: the first, and only then an ancestor's own name matches too.
    Bare,
    Nth(usize),
    All,
}

/// One step of a reference.
enum Selector<'a> {
    Name(&'a str),
    Class(&'a str),
    Manager(&'a str),
}

/// What `reference` names from node `current`, in order; empty if nothing.
pub(crate) fn resolve(form: &Model, current: NodeId, reference: &str) -> Vec<Som> {
    let reference = reference.trim();
    let absolute = ["xfa.form.", "xfa[0].form[0].", "$form."].iter().find_map(|p| reference.strip_prefix(p));
    let (start, rest) = match absolute {
        Some(rest) => (Start::Root, rest),
        None if reference == "$" => return vec![Som::Node(current)],
        None => match reference.strip_prefix("$.") {
            Some(rest) => (Start::Here, rest),
            None => (Start::Search, reference),
        },
    };
    let mut steps = rest.split('.');
    let Some(first) = steps.next().and_then(parse) else { return Vec::new() };
    let mut found = match start {
        Start::Here => pick(form, current, &first.0, first.1),
        Start::Root => {
            let root = form.root();
            match first.0 {
                Selector::Name(n)
                    if form.node(root).name.as_deref() == Some(n) && matches!(first.1, Index::Bare | Index::Nth(0)) =>
                {
                    vec![Som::Node(root)]
                }
                _ => Vec::new(),
            }
        }
        Start::Search => search(form, current, &first.0, first.1),
    };
    for step in steps {
        let Some((selector, index)) = parse(step) else { return Vec::new() };
        found = found
            .into_iter()
            .filter_map(|s| match s {
                Som::Node(n) => Some(n),
                Som::Manager(..) => None,
            })
            .flat_map(|n| pick(form, n, &selector, index))
            .collect();
    }
    found
}

/// The node or manager a script's bare name `name` stands for, from node `current` (see the
/// module's search); None if it names none.
pub(crate) fn name(form: &Model, current: NodeId, name: &str) -> Option<Som> {
    if name.is_empty() || name.starts_with('$') || name.starts_with('#') || name.contains(['.', '[']) {
        return None;
    }
    let (selector, index) = parse(name)?;
    search(form, current, &selector, index).into_iter().next()
}

enum Start {
    Root,
    Here,
    Search,
}

fn parse(step: &str) -> Option<(Selector<'_>, Index)> {
    let (body, index) = match step.strip_suffix(']').and_then(|s| s.split_once('[')) {
        Some((body, "*")) => (body, Index::All),
        Some((body, n)) => (body, Index::Nth(n.trim().parse().ok()?)),
        None => (step, Index::Bare),
    };
    let selector = if let Some(class) = body.strip_prefix('#') {
        Selector::Class(class)
    } else if let Some(name) = body.strip_prefix('_').filter(|n| !n.is_empty()) {
        Selector::Manager(name)
    } else {
        Selector::Name(body)
    };
    if body.is_empty() {
        return None;
    }
    Some((selector, index))
}

/// The first step searched for from `current` up.
fn search(form: &Model, current: NodeId, selector: &Selector, index: Index) -> Vec<Som> {
    let mut at = Some(current);
    while let Some(n) = at {
        let found = pick(form, n, selector, index);
        if !found.is_empty() {
            return found;
        }
        if let Selector::Name(name) = selector
            && form.node(n).name.as_deref() == Some(*name)
            && matches!(index, Index::Bare)
        {
            return vec![Som::Node(n)];
        }
        at = form.node(n).parent;
    }
    Vec::new()
}

/// What `selector` and `index` pick among node `n`'s children.
fn pick(form: &Model, n: NodeId, selector: &Selector, index: Index) -> Vec<Som> {
    let matches: Vec<Som> = match *selector {
        Selector::Name(name) => form.named_children(n, name).into_iter().map(Som::Node).collect(),
        Selector::Class(class) => form
            .node(n)
            .children
            .iter()
            .filter(|&&c| form.node(c).kind.element() == class)
            .map(|&c| Som::Node(c))
            .collect(),
        // A child named so (`_1`) comes before a manager.
        Selector::Manager(name) if form.named_children(n, &format!("_{name}")).is_empty() => {
            return form.instance_parent(n, name).map(|p| Som::Manager(p, name.into())).into_iter().collect();
        }
        Selector::Manager(name) => form.named_children(n, &format!("_{name}")).into_iter().map(Som::Node).collect(),
    };
    match index {
        Index::All => matches,
        Index::Bare => matches.into_iter().take(1).collect(),
        Index::Nth(i) => matches.into_iter().nth(i).into_iter().collect(),
    }
}
