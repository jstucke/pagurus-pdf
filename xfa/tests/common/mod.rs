//! Helpers shared by the integration tests.

use xfa::{Form, NodeId, Presence, Scripts};

/// A node in a [`snapshot`]: its path, presence and value.
pub type Shot = (String, Presence, Option<String>);

/// `form` with its scripts opened, as the form view opens it; no script fails on the way.
pub fn opened(mut form: Form) -> (Form, Scripts) {
    let mut scripts = Scripts::new(&form);
    scripts.open(&mut form);
    assert_eq!(scripts.take_errors(), Vec::<String>::new(), "opening");
    (form, scripts)
}

/// Every node of `form` in template order: its path (names with their index among same-named
/// siblings), presence and value.
pub fn snapshot(form: &Form) -> Vec<Shot> {
    fn walk(form: &Form, id: NodeId, path: String, out: &mut Vec<Shot>) {
        let node = form.node(id);
        out.push((path.clone(), node.presence, form.value(id)));
        let mut seen: Vec<(Option<&str>, usize)> = Vec::new();
        for &c in &node.children {
            let child = form.node(c);
            let name = child.name.as_deref();
            let index = match seen.iter_mut().find(|(n, _)| *n == name) {
                Some((_, i)) => {
                    *i += 1;
                    *i
                }
                None => {
                    seen.push((name, 0));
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
