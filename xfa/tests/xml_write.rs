//! The XML writer (`Xml::write`), which writes the datasets packet: namespaces as they change,
//! the data packet's own with the prefix `xfa`, and what XML gives a meaning escaped.

use xfa::xml::{Xml, XmlId};

/// An attribute: its name, namespace and value.
type Attr = (String, Option<String>, String);
/// An element: its name, namespace, attributes and text.
type Entry = (String, Option<String>, Vec<Attr>, String);

/// Each element of `xml` in document order.
fn outline(xml: &Xml) -> Vec<Entry> {
    xml.descendants(xml.root())
        .into_iter()
        .map(|id: XmlId| {
            let e = xml.get(id);
            let attrs = e.attributes.iter().map(|a| (a.name.clone(), a.namespace.clone(), a.value.clone())).collect();
            (e.name.clone(), e.namespace.clone(), attrs, xml.text(id))
        })
        .collect()
}

#[test]
fn a_packet_written_reads_back_the_same_with_its_namespaces_attributes_and_text() {
    let packet = r#"<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><F xfa:dataNode="dataGroup"><A a="x &quot;y&quot;&#10;z">1 &lt; 2 &amp; 3</A></F></xfa:data><dd:dataDescription xmlns:dd="http://ns.adobe.com/data-description/" dd:name="F"><F><A dd:minOccur="0"/></F></dd:dataDescription><x:other xmlns:x="urn:other" xml:lang="de"><x:in/></x:other></xfa:datasets>"#;
    let xml = Xml::parse(packet.as_bytes()).unwrap();
    let written = xml.write();
    let text = std::str::from_utf8(&written).unwrap();
    assert!(text.starts_with(r#"<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/">"#), "{text}");
    assert!(text.contains(r#"<F xfa:dataNode="dataGroup">"#), "{text}");
    assert!(text.contains("1 &lt; 2 &amp; 3"), "{text}");
    let again = Xml::parse(&written).expect("well-formed");
    assert_eq!(outline(&again), outline(&xml));
}
