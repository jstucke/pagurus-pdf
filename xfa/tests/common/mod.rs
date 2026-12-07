//! Helpers shared by the integration tests.

use xfa::{Form, Kind, NodeId, Presence};

/// A node in a [`snapshot`]: its path, presence and value.
pub type Shot = (String, Presence, Option<String>);

/// `form` with its scripts opened, as the form view opens it; no script fails on the way.
#[allow(dead_code)]
pub fn opened(mut form: Form) -> Form {
    let outcome = form.open();
    assert_eq!(outcome.errors, Vec::<String>::new(), "opening");
    form
}

/// The children of `id` named `name`, looking through unnamed containers, in order.
#[allow(dead_code)]
pub fn named_children(form: &Form, id: NodeId, name: &str) -> Vec<NodeId> {
    let mut out = Vec::new();
    for &c in &form.node(id).children {
        let node = form.node(c);
        match &node.name {
            Some(n) if n == name => out.push(c),
            None if matches!(node.kind, Kind::Subform | Kind::PageSet | Kind::PageArea) => {
                out.extend(named_children(form, c, name));
            }
            _ => {}
        }
    }
    out
}

/// Every node of `form` in template order: its path (names with their index among same-named
/// siblings), presence and value.
#[allow(dead_code)]
pub fn snapshot(form: &Form) -> Vec<Shot> {
    fn walk(form: &Form, id: NodeId, path: String, out: &mut Vec<Shot>) {
        let node = form.node(id);
        out.push((path.clone(), node.presence, form.value(id)));
        let mut seen: Vec<(Option<String>, usize)> = Vec::new();
        for &c in &node.children {
            let child = form.node(c);
            let name = child.name.as_deref();
            let index = match seen.iter_mut().find(|(n, _)| n.as_deref() == name) {
                Some((_, i)) => {
                    *i += 1;
                    *i
                }
                None => {
                    seen.push((child.name.clone(), 0));
                    0
                }
            };
            let label = format!("{:?}:{}", child.kind, name.unwrap_or("#"));
            walk(form, c, format!("{path}.{label}[{index}]"), out);
        }
    }
    let mut out = Vec::new();
    let root = form.node(form.root()).name.clone().unwrap_or_default();
    walk(form, form.root(), root, &mut out);
    out
}
