//! The page tree as structural edits (delete, reorder and insert) rewrite it: flat,
//! every page a kid of the root `/Pages` node.
//!
//! [`read`] walks the tree from the catalog's `/Pages` the way hayro does (so its leaves are
//! hayro's pages, in the same order), noting for each page what it inherits from the nodes
//! above it: `/MediaBox`, `/CropBox`, `/Rotate` and `/Resources`. A page that hangs under
//! another node than the root gets those written on itself when the tree is flattened, so it
//! shows the same once the node it inherited them from is no longer its parent.
//!
//! Printing chosen pages prunes the tree instead ([`Tree::pruned`]): the nodes keep their
//! places, and lose the kids that lead to no chosen page, so every `/Parent` stays true.

use std::collections::{BTreeSet, HashMap, HashSet};

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict as HayroDict, MaybeRef, Name, Object, ObjectIdentifier};

use crate::edit::EditError;
use crate::writer::{Dict, Value};

/// The entries a page inherits from the page tree nodes above it (ISO 32000-1 §7.7.3.4).
pub(crate) const INHERITED: [&[u8]; 4] = [b"MediaBox", b"CropBox", b"Rotate", b"Resources"];

/// How deep the page tree may go before it's taken as damaged.
const MAX_DEPTH: usize = 256;

/// A page as the tree has it.
pub(crate) struct Leaf {
    /// The page dictionary's object.
    pub(crate) id: ObjectIdentifier,
    /// It hangs right under the root, and its `/Parent` says so: flattening leaves it be.
    pub(crate) under_root: bool,
    /// What it inherits, the nearest node's value for each key it doesn't have itself.
    pub(crate) inherited: Vec<(&'static [u8], Value)>,
    /// The nodes it hangs under, from the root down to its parent (None for a node that's no
    /// object of its own).
    path: Vec<Option<ObjectIdentifier>>,
}

/// A node as the tree has it, by its object.
struct Node<'a> {
    dict: HayroDict<'a>,
    /// The node the walk found it under (None for the root).
    parent: Option<ObjectIdentifier>,
}

/// The page tree: its root node and its pages, in order.
pub(crate) struct Tree<'a> {
    /// The root node's object: the catalog's `/Pages`.
    pub(crate) root_id: ObjectIdentifier,
    /// The root node's dictionary.
    pub(crate) root: HayroDict<'a>,
    /// The pages, in the order hayro lists them.
    pub(crate) leaves: Vec<Leaf>,
    /// The nodes that are objects of their own, the root included.
    nodes: HashMap<ObjectIdentifier, Node<'a>>,
}

impl Tree<'_> {
    /// Page dictionary `page` (a leaf of this tree) as it is once the tree is flat: with what it
    /// inherited written on itself and the root as its `/Parent`. None if it needs no change.
    pub(crate) fn flat_page(&self, leaf: &Leaf, page: &HayroDict<'_>) -> Option<Dict> {
        if leaf.under_root {
            return None;
        }
        let mut dict = Dict::from_hayro(page);
        for (key, value) in &leaf.inherited {
            dict.set(key, value.clone());
        }
        dict.set(b"Parent", Value::Ref(self.root_id));
        Some(dict)
    }

    /// The nodes to rewrite so that the tree holds only pages `keep` (by number): each node above
    /// a kept page that loses pages, with only the kids that lead to a kept page (each once) and
    /// its `/Count` to match. Pages and nodes keep their objects, places and `/Parent`, so what
    /// the pages inherit stays where it is. An error if such a node isn't an object of its own or
    /// lists a kid that isn't.
    pub(crate) fn pruned(&self, keep: &BTreeSet<usize>) -> Result<Vec<(ObjectIdentifier, Dict)>, EditError> {
        // Under each node: how many pages, and how many of them are kept.
        let mut under: HashMap<Option<ObjectIdentifier>, (i64, i64)> = HashMap::new();
        // Each page by its object: the node the walk found it under, and whether it's kept.
        let mut pages: HashMap<ObjectIdentifier, (Option<ObjectIdentifier>, bool)> = HashMap::new();
        for (i, leaf) in self.leaves.iter().enumerate() {
            let kept = keep.contains(&i);
            pages.insert(leaf.id, (leaf.path.last().copied().flatten(), kept));
            for &node in &leaf.path {
                let n = under.entry(node).or_default();
                n.0 += 1;
                n.1 += i64::from(kept);
            }
        }
        // Does `kid`, listed by node `node`, stay there? Only where the walk found it, as hayro
        // reads a kid listed twice only there.
        let stays = |node: ObjectIdentifier, kid: ObjectIdentifier| match pages.get(&kid) {
            Some(&(parent, kept)) => parent == Some(node) && kept,
            None => {
                self.nodes.get(&kid).is_some_and(|n| n.parent == Some(node))
                    && under.get(&Some(kid)).is_some_and(|&(_, kept)| kept > 0)
            }
        };
        let mut rewritten = Vec::new();
        for (&node, &(all, kept)) in &under {
            if kept == 0 || kept == all {
                continue;
            }
            let id = node.ok_or(EditError::Damaged)?;
            let dict = &self.nodes.get(&id).ok_or(EditError::Damaged)?.dict;
            let mut seen = HashSet::new();
            let mut kids = Vec::new();
            for kid in dict.get::<Array<'_>>(b"Kids").ok_or(EditError::Damaged)?.raw_iter() {
                let MaybeRef::Ref(r) = kid else { return Err(EditError::Damaged) };
                let kid = ObjectIdentifier::new(r.obj_number, r.gen_number);
                if stays(id, kid) && seen.insert(kid) {
                    kids.push(Value::Ref(kid));
                }
            }
            let mut dict = Dict::from_hayro(dict);
            dict.set(b"Kids", Value::Array(kids));
            dict.set(b"Count", Value::Int(kept));
            rewritten.push((id, dict));
        }
        Ok(rewritten)
    }

    /// Does the root node give its pages `key` (one of the entries pages inherit)?
    pub(crate) fn root_gives(&self, key: &[u8]) -> bool {
        has(&self.root, key)
    }

    /// The root node with `kids` as its only kids, in order.
    pub(crate) fn flat_root(&self, kids: impl Iterator<Item = ObjectIdentifier>) -> Dict {
        let kids: Vec<Value> = kids.map(Value::Ref).collect();
        let mut dict = Dict::from_hayro(&self.root);
        dict.set(b"Count", Value::Int(kids.len() as i64));
        dict.set(b"Kids", Value::Array(kids));
        dict
    }
}

/// One node being walked: its kids still to go, and what its pages inherit.
struct Frame<'a> {
    /// None for a node that's no object of its own (a page can't name it as its parent).
    id: Option<ObjectIdentifier>,
    /// Its kids not walked yet.
    kids: std::vec::IntoIter<MaybeRef<Object<'a>>>,
    /// What the pages under it inherit: its own entries, else the nearest node's above it.
    inherited: Vec<(&'static [u8], Value)>,
}

impl<'a> Frame<'a> {
    /// Node `dict` (object `id`) under a node whose pages inherit `inherited`; None if it has no
    /// kids (hayro skips such a node).
    fn new(
        id: Option<ObjectIdentifier>,
        dict: &HayroDict<'a>,
        mut inherited: Vec<(&'static [u8], Value)>,
    ) -> Option<Self> {
        for key in INHERITED {
            if let Some(v) = dict.get_raw::<Object<'_>>(key).filter(|_| has(dict, key)) {
                inherited.retain(|(k, _)| *k != key);
                inherited.push((key, Value::from_hayro(&v)));
            }
        }
        let kids: Vec<_> = dict.get::<Array<'a>>(b"Kids")?.raw_iter().collect();
        Some(Frame { id, kids: kids.into_iter(), inherited })
    }
}

/// Does `dict` have `key`? A `null` value, or a reference to nothing, is no value (ISO 32000-1
/// §7.3.9): the page inherits it as if the key weren't there, as hayro has it.
fn has(dict: &HayroDict<'_>, key: &[u8]) -> bool {
    !matches!(dict.get::<Object<'_>>(key), None | Some(Object::Null(_)))
}

/// `pdf`'s page tree, its leaves matching `pdf.pages()` one for one. An error if it can't be
/// rewritten: no root node by reference, a page that isn't an object of its own, or pages hayro
/// found some other way than through the tree.
pub(crate) fn read<'a>(pdf: &'a Pdf) -> Result<Tree<'a>, EditError> {
    let xref = pdf.xref();
    let catalog = xref.get::<HayroDict<'a>>(xref.root_id()).ok_or(EditError::Damaged)?;
    let r = catalog.get_ref(b"Pages").ok_or(EditError::Damaged)?;
    let root_id = ObjectIdentifier::new(r.obj_number, r.gen_number);
    let root = xref.get::<HayroDict<'a>>(root_id).ok_or(EditError::Damaged)?;
    let mut visited = HashSet::from([root_id]);
    let mut leaves = Vec::new();
    let mut nodes = HashMap::from([(root_id, Node { dict: root.clone(), parent: None })]);
    let mut stack = vec![Frame::new(Some(root_id), &root, Vec::new()).ok_or(EditError::Damaged)?];
    while let Some(frame) = stack.last_mut() {
        let Some(kid) = frame.kids.next() else {
            stack.pop();
            continue;
        };
        let (id, dict) = match kid {
            MaybeRef::Ref(r) => {
                let id = ObjectIdentifier::new(r.obj_number, r.gen_number);
                if !visited.insert(id) {
                    continue;
                }
                (Some(id), xref.get::<HayroDict<'a>>(id))
            }
            MaybeRef::NotRef(o) => (None, o.into_dict()),
        };
        let Some(dict) = dict else { continue };
        if dict.get::<Name<'_>>(b"Type").as_deref() == Some(b"Pages".as_slice()) {
            let inherited = frame.inherited.clone();
            let parent = frame.id;
            if let Some(child) = Frame::new(id, &dict, inherited) {
                if stack.len() > MAX_DEPTH {
                    return Err(EditError::Damaged);
                }
                if let Some(id) = id {
                    nodes.insert(id, Node { dict, parent });
                }
                stack.push(child);
            }
        } else {
            // hayro takes anything that isn't a node as a page.
            let id = id.ok_or(EditError::Damaged)?;
            let parent = dict.get_ref(b"Parent").map(|r| ObjectIdentifier::new(r.obj_number, r.gen_number));
            let inherited = frame.inherited.iter().filter(|(k, _)| !has(&dict, k)).cloned().collect::<Vec<_>>();
            let under_root = frame.id == Some(root_id) && parent == Some(root_id);
            let path = stack.iter().map(|f| f.id).collect();
            leaves.push(Leaf { id, under_root, inherited, path });
        }
    }
    let pages = pdf.pages();
    let matches =
        leaves.len() == pages.len() && leaves.iter().zip(pages.iter()).all(|(l, p)| p.raw().obj_id() == Some(l.id));
    if !matches {
        return Err(EditError::Damaged);
    }
    Ok(Tree { root_id, root, leaves, nodes })
}
