//! An owned XML tree: a packet read once, then looked at (the template, the form packet) or
//! changed (the data, where the merge adds what the template binds and the data lacks).
//! Elements live in one arena and are named by [`XmlId`]; names are local names, with the
//! namespace kept beside them.

/// An element of an [`Xml`] tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct XmlId(usize);

/// An element: its name, attributes and content.
#[derive(Debug, Clone)]
pub struct Element {
    /// The local name (`datasets` for `xfa:datasets`).
    pub name: String,
    /// The namespace's URI (not the prefix), None if in none.
    pub namespace: Option<String>,
    /// Each attribute's local name, namespace and value, in document order.
    pub attributes: Vec<Attribute>,
    pub children: Vec<Content>,
    /// None for the root.
    pub parent: Option<XmlId>,
}

/// An attribute: its local name, its namespace's URI (None if in none, as unprefixed
/// attributes are) and its value.
#[derive(Debug, Clone)]
pub struct Attribute {
    pub name: String,
    pub namespace: Option<String>,
    pub value: String,
}

/// What an element holds, in order.
#[derive(Debug, Clone)]
pub enum Content {
    Element(XmlId),
    Text(String),
}

/// A whole XML tree.
#[derive(Debug, Clone)]
pub struct Xml {
    elements: Vec<Element>,
    root: XmlId,
}

impl Xml {
    /// The tree in `bytes`; None if they aren't well-formed XML (in UTF-8 or UTF-16 with a
    /// byte order mark).
    pub fn parse(bytes: &[u8]) -> Option<Xml> {
        let text = decode(bytes)?;
        let doc = roxmltree::Document::parse(&text).ok()?;
        let mut xml = Xml { elements: Vec::new(), root: XmlId(0) };
        xml.root = xml.add(doc.root_element(), None);
        Some(xml)
    }

    /// A tree of one empty element.
    pub fn new(name: &str, namespace: Option<&str>) -> Xml {
        let mut xml = Xml { elements: Vec::new(), root: XmlId(0) };
        xml.root = xml.push(Element {
            name: name.into(),
            namespace: namespace.map(Into::into),
            attributes: Vec::new(),
            children: Vec::new(),
            parent: None,
        });
        xml
    }

    fn add(&mut self, node: roxmltree::Node<'_, '_>, parent: Option<XmlId>) -> XmlId {
        let id = self.push(Element {
            name: node.tag_name().name().into(),
            namespace: node.tag_name().namespace().map(Into::into),
            attributes: node
                .attributes()
                .map(|a| Attribute {
                    name: a.name().into(),
                    namespace: a.namespace().map(Into::into),
                    value: a.value().into(),
                })
                .collect(),
            children: Vec::new(),
            parent,
        });
        for child in node.children() {
            let content = if child.is_element() {
                Content::Element(self.add(child, Some(id)))
            } else if child.is_text() {
                Content::Text(child.text().unwrap_or_default().into())
            } else {
                continue;
            };
            self.elements[id.0].children.push(content);
        }
        id
    }

    fn push(&mut self, element: Element) -> XmlId {
        self.elements.push(element);
        XmlId(self.elements.len() - 1)
    }

    /// The root element.
    pub fn root(&self) -> XmlId {
        self.root
    }

    /// Element `id`, with all it holds.
    pub fn get(&self, id: XmlId) -> &Element {
        &self.elements[id.0]
    }

    /// `id`'s local name.
    pub fn name(&self, id: XmlId) -> &str {
        &self.elements[id.0].name
    }

    /// The value of `id`'s attribute `name` (in any namespace).
    pub fn attr(&self, id: XmlId, name: &str) -> Option<&str> {
        self.elements[id.0].attributes.iter().find(|a| a.name == name).map(|a| a.value.as_str())
    }

    /// The element holding `id`, None for the root.
    pub fn parent(&self, id: XmlId) -> Option<XmlId> {
        self.elements[id.0].parent
    }

    /// `id`'s child elements, in order.
    pub fn children(&self, id: XmlId) -> impl Iterator<Item = XmlId> + '_ {
        self.elements[id.0].children.iter().filter_map(|c| match c {
            Content::Element(e) => Some(*e),
            Content::Text(_) => None,
        })
    }

    /// `id`'s first child element named `name`.
    pub fn child(&self, id: XmlId, name: &str) -> Option<XmlId> {
        self.children(id).find(|&c| self.name(c) == name)
    }

    /// The text directly in `id` (not in its child elements), joined.
    pub fn text(&self, id: XmlId) -> String {
        self.elements[id.0]
            .children
            .iter()
            .filter_map(|c| match c {
                Content::Text(t) => Some(t.as_str()),
                Content::Element(_) => None,
            })
            .collect()
    }

    /// `id` and every element under it, in document order.
    pub fn descendants(&self, id: XmlId) -> Vec<XmlId> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(e) = stack.pop() {
            out.push(e);
            let children: Vec<XmlId> = self.children(e).collect();
            stack.extend(children.into_iter().rev());
        }
        out
    }

    /// A new element `name` in `namespace`, appended to `parent`'s children.
    pub fn append(&mut self, parent: XmlId, name: &str, namespace: Option<&str>) -> XmlId {
        let id = self.push(Element {
            name: name.into(),
            namespace: namespace.map(Into::into),
            attributes: Vec::new(),
            children: Vec::new(),
            parent: Some(parent),
        });
        self.elements[parent.0].children.push(Content::Element(id));
        id
    }

    /// Sets `id`'s attribute `name` in `namespace`, adding it if it's not there.
    pub fn set_attr(&mut self, id: XmlId, name: &str, namespace: Option<&str>, value: &str) {
        let attributes = &mut self.elements[id.0].attributes;
        match attributes.iter_mut().find(|a| a.name == name && a.namespace.as_deref() == namespace) {
            Some(a) => a.value = value.into(),
            None => attributes.push(Attribute {
                name: name.into(),
                namespace: namespace.map(Into::into),
                value: value.into(),
            }),
        }
    }

    /// Makes `text` the only text in `id` (keeping its child elements).
    pub fn set_text(&mut self, id: XmlId, text: &str) {
        let children = &mut self.elements[id.0].children;
        children.retain(|c| matches!(c, Content::Element(_)));
        if !text.is_empty() {
            children.insert(0, Content::Text(text.into()));
        }
    }
}

impl Xml {
    /// The tree as UTF-8 XML, without a declaration: the data packet's own namespace
    /// with the prefix `xfa` (as Reader writes it), another element namespace as the default
    /// one, declared where it changes, and other attribute namespaces with prefixes of their own.
    pub fn write(&self) -> Vec<u8> {
        let mut out = String::new();
        self.write_element(self.root, &mut Vec::new(), &mut out);
        out.into_bytes()
    }

    /// Writes element `id` and what it holds; `scope` holds the namespace declarations in
    /// force (a prefix, None for the default namespace, and its URI, None for none).
    fn write_element(&self, id: XmlId, scope: &mut Vec<(Option<String>, Option<String>)>, out: &mut String) {
        let e = &self.elements[id.0];
        let declared = scope.len();
        let in_scope = |scope: &[(Option<String>, Option<String>)], prefix: Option<&str>| -> Option<Option<String>> {
            scope.iter().rev().find(|(p, _)| p.as_deref() == prefix).map(|(_, uri)| uri.clone())
        };
        let mut declarations = Vec::new();
        let mut declare = |scope: &mut Vec<_>, prefix: Option<&str>, uri: Option<&str>| {
            let attr = prefix.map_or_else(|| "xmlns".to_string(), |p| format!("xmlns:{p}"));
            declarations.push(format!(" {attr}=\"{}\"", escape(uri.unwrap_or_default(), true)));
            scope.push((prefix.map(Into::into), uri.map(Into::into)));
        };
        let name = match e.namespace.as_deref() {
            Some(DATA) => {
                if in_scope(scope, Some("xfa")) != Some(Some(DATA.into())) {
                    declare(scope, Some("xfa"), Some(DATA));
                }
                format!("xfa:{}", e.name)
            }
            ns => {
                // The default namespace: none unless declared.
                if in_scope(scope, None).flatten().as_deref() != ns {
                    declare(scope, None, ns);
                }
                e.name.clone()
            }
        };
        let mut attributes = String::new();
        for a in &e.attributes {
            let prefix = match a.namespace.as_deref() {
                None => None,
                Some(XML) => Some("xml".to_string()),
                Some(DATA) => {
                    if in_scope(scope, Some("xfa")) != Some(Some(DATA.into())) {
                        declare(scope, Some("xfa"), Some(DATA));
                    }
                    Some("xfa".to_string())
                }
                Some(uri) => {
                    let found = scope.iter().rev().find(|(p, u)| p.is_some() && u.as_deref() == Some(uri));
                    match found {
                        Some((p, _)) => p.clone(),
                        None => {
                            let p = format!("ns{}", scope.len());
                            declare(scope, Some(&p), Some(uri));
                            Some(p)
                        }
                    }
                }
            };
            let qualified = prefix.map_or_else(|| a.name.clone(), |p| format!("{p}:{}", a.name));
            attributes += &format!(" {qualified}=\"{}\"", escape(&a.value, true));
        }
        out.push('<');
        out.push_str(&name);
        declarations.iter().for_each(|d| out.push_str(d));
        out.push_str(&attributes);
        if e.children.is_empty() {
            out.push_str("/>");
        } else {
            out.push('>');
            for c in &e.children {
                match c {
                    Content::Text(t) => out.push_str(&escape(t, false)),
                    Content::Element(child) => self.write_element(*child, scope, out),
                }
            }
            out.push_str("</");
            out.push_str(&name);
            out.push('>');
        }
        scope.truncate(declared);
    }
}

/// The data packet's namespace.
const DATA: &str = crate::form::DATA_NAMESPACE;
/// The namespace of `xml:` attributes, which needs no declaration.
const XML: &str = "http://www.w3.org/XML/1998/namespace";

/// `text` with the characters XML gives a meaning escaped, quotes too in an attribute.
fn escape(text: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\r' => out.push_str("&#xD;"),
            '\n' | '\t' if attribute => out.push_str(&format!("&#x{:X};", c as u32)),
            _ => out.push(c),
        }
    }
    out
}

/// `bytes` as text: UTF-16 with a byte order mark, else UTF-8 (with or without one).
fn decode(bytes: &[u8]) -> Option<String> {
    let utf16 = |be: bool, rest: &[u8]| {
        let (pairs, odd) = rest.as_chunks::<2>();
        if !odd.is_empty() {
            return None;
        }
        let units = pairs.iter().map(|&u| if be { u16::from_be_bytes(u) } else { u16::from_le_bytes(u) });
        char::decode_utf16(units).collect::<Result<String, _>>().ok()
    };
    match bytes {
        [0xFE, 0xFF, rest @ ..] => utf16(true, rest),
        [0xFF, 0xFE, rest @ ..] => utf16(false, rest),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).ok(),
        _ => String::from_utf8(bytes.to_vec()).ok(),
    }
}
