//! A dynamic form's packets: a catalog with `/NeedsRendering true` asks the reader to lay the
//! form out from the XML packets in `/AcroForm /XFA` (`template`, `datasets`, `form`, …)
//! instead of drawing the pages it stores (ADR 0008). Only the packets are read here; the
//! `xfa` crate makes a form of them. Of a form that shows its pages, only what its `config`
//! packet says about its fields is read ([`fields_from_template`]).

use std::fmt;

use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Object, Stream, String as PdfString};
use hayro::hayro_syntax::xref::XRef;
use quick_xml::events::Event;

use crate::EditError;
use crate::objects::resolve;
use crate::text_string::text_string;
use crate::writer::{self, Dict as WDict, Obj, Update, Value};

/// The packets of a dynamic form, in the order of its `/XFA` array: each one's name and its
/// decoded stream bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormPackets {
    /// Each packet's name (`template`, `datasets`, …) and decoded bytes.
    pub packets: Vec<(String, Vec<u8>)>,
    /// Can a packet be added without changing the catalog: `/AcroForm` or `/XFA` is an object
    /// of its own, not written inline in the catalog (which is never changed, ADR 0008)?
    pub can_add: bool,
}

impl FormPackets {
    /// The bytes of the first packet named `name` (`template`, `datasets`, `form`, `localeSet`).
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.packets.iter().find(|(n, _)| n == name).map(|(_, b)| b.as_slice())
    }

    /// Can packets `names` be written: each is there already (a new version of its stream), or
    /// a packet can be added?
    pub fn can_write(&self, names: &[&str]) -> bool {
        self.can_add || names.iter().all(|n| self.get(n).is_some())
    }
}

/// Why a document that asks to be laid out from its packets has none to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormPacketsError {
    /// No `/AcroForm /XFA`.
    Missing,
    /// `/XFA` is one stream holding the whole form, not an array of packets.
    NotAnArray,
    /// `/XFA` isn't a list of names and streams, or a stream can't be decoded.
    Damaged,
}

impl fmt::Display for FormPacketsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FormPacketsError::Missing => "the form's packets are missing",
            FormPacketsError::NotAnArray => "the form is stored as one packet, which isn't supported",
            FormPacketsError::Damaged => "the form's packets are damaged",
        })
    }
}

/// Does the document with catalog `catalog` ask to be laid out from its packets?
pub(crate) fn is_dynamic(catalog: &Dict<'_>) -> bool {
    catalog.get::<bool>(b"NeedsRendering") == Some(true)
}

/// The packets of the document whose cross-reference data is `xref`: None unless its catalog
/// has `/NeedsRendering true`.
pub(crate) fn read(xref: &XRef) -> Option<Result<FormPackets, FormPacketsError>> {
    let catalog = xref.get::<Dict<'_>>(xref.root_id())?;
    if !is_dynamic(&catalog) {
        return None;
    }
    let acroform = catalog.get::<Dict<'_>>(b"AcroForm");
    let xfa = acroform.as_ref().map_or(Entry::Absent, |f| entry(f, b"XFA", xref));
    let is_ref = |d: &Dict<'_>, key: &[u8]| matches!(d.get_raw::<Object<'_>>(key), Some(MaybeRef::Ref(_)));
    let can_add = is_ref(&catalog, b"AcroForm") || acroform.as_ref().is_some_and(|f| is_ref(f, b"XFA"));
    Some(match xfa {
        Entry::Absent => Err(FormPacketsError::Missing),
        Entry::Value(Object::Stream(_)) => Err(FormPacketsError::NotAnArray),
        Entry::Value(Object::Array(array)) => packets(&array, xref).map(|packets| FormPackets { packets, can_add }),
        Entry::Value(_) | Entry::Dangling => Err(FormPacketsError::Damaged),
    })
}

/// The packets in `/XFA` array `array`: pairs of a name and a stream.
fn packets(array: &Array<'_>, xref: &XRef) -> Result<Vec<(String, Vec<u8>)>, FormPacketsError> {
    let mut items: Vec<_> = array.raw_iter().map(|item| resolve(item, xref)).collect();
    if items.is_empty() || items.len() % 2 != 0 {
        return Err(FormPacketsError::Damaged);
    }
    let packets = items
        .chunks_mut(2)
        .map(|pair| {
            let name = pair[0].take().and_then(|o| PdfString::try_from(o).ok());
            let stream = pair[1].take().and_then(|o| Stream::try_from(o).ok());
            let (Some(name), Some(stream)) = (name, stream) else { return Err(FormPacketsError::Damaged) };
            let data = decoded(&stream, xref).ok_or(FormPacketsError::Damaged)?;
            Ok((text_string(name.as_bytes()), data))
        })
        .collect::<Result<_, _>>()?;
    Ok(packets)
}

/// Does Acrobat build the fields of the form with catalog `catalog` from its template, though it
/// shows its pages? It does where the config packet says `dynamicRender` `required` (so in a
/// dynamic form it has signed: its pages are drawn then, but its packets stay), and shows no
/// field that only the document has. True too if there's a config packet that can't be read, as
/// it may say so.
pub(crate) fn fields_from_template(catalog: &Dict<'_>, xref: &XRef) -> bool {
    let Some(acroform) = catalog.get::<Dict<'_>>(b"AcroForm") else { return false };
    match entry(&acroform, b"XFA", xref) {
        Entry::Value(Object::Array(array)) => match config_packet(&array, xref) {
            Ok(None) => false,
            Ok(Some(config)) => requires_dynamic_render(&config, 0).unwrap_or(true),
            Err(_) => true,
        },
        // The whole form, the config packet being one of its root's elements.
        Entry::Value(Object::Stream(whole)) => {
            decoded(&whole, xref).and_then(|whole| requires_dynamic_render(&whole, 1)).unwrap_or(true)
        }
        Entry::Absent | Entry::Dangling | Entry::Value(_) => false,
    }
}

/// The decoded config packet in `/XFA` array `array`, if it has one; the other packets may be
/// damaged.
fn config_packet(array: &Array<'_>, xref: &XRef) -> Result<Option<Vec<u8>>, FormPacketsError> {
    let mut items = array.raw_iter().map(|item| resolve(item, xref));
    while let Some(name) = items.next() {
        let name = name.and_then(|o| PdfString::try_from(o).ok()).ok_or(FormPacketsError::Damaged)?;
        let stream = items.next().flatten();
        if text_string(name.as_bytes()) == "config" {
            let stream = stream.and_then(|o| Stream::try_from(o).ok());
            return stream.and_then(|s| decoded(&s, xref)).map(Some).ok_or(FormPacketsError::Damaged);
        }
    }
    Ok(None)
}

/// Does `xml`, whose config element is its root (`config_depth` 0) or one of the root's elements
/// (1), say `dynamicRender` `required`? None if it can't be read. Read as a stream, so in linear
/// time whatever the document holds: this runs on each one as it opens.
fn requires_dynamic_render(xml: &[u8], config_depth: usize) -> Option<bool> {
    const PATH: [&[u8]; 4] = [b"config", b"acrobat", b"acrobat7", b"dynamicRender"];
    let mut reader = quick_xml::Reader::from_reader(xml);
    reader.config_mut().allow_dangling_amp = true;
    // The elements open, and how many of `PATH` they are.
    let (mut depth, mut on_path) = (0, 0);
    let mut value = Vec::new();
    let mut has_root = false;
    loop {
        match reader.read_event().ok()? {
            Event::Start(element) => {
                if depth == config_depth + on_path && PATH.get(on_path) == Some(&element.local_name().as_ref()) {
                    on_path += 1;
                }
                (depth, has_root) = (depth + 1, true);
            }
            Event::End(_) => {
                depth -= 1;
                if on_path > 0 && depth == config_depth + on_path - 1 {
                    if on_path == PATH.len() && value.trim_ascii() == b"required" {
                        return Some(true);
                    }
                    (on_path, value) = (on_path - 1, Vec::new());
                }
            }
            Event::Empty(_) => has_root = true,
            Event::Text(text) if on_path == PATH.len() => value.extend_from_slice(&text),
            Event::CData(text) if on_path == PATH.len() => value.extend_from_slice(&text),
            // Nobody writes the value with character references.
            Event::GeneralRef(_) if on_path == PATH.len() => return None,
            Event::Eof => return (has_root && depth == 0).then_some(false),
            _ => {}
        }
    }
}

/// Writes `packets` (each a name and its new XML) into `update` as the dynamic form's: each
/// as a new version of its packet's stream, Flate-compressed, or as a new stream added to
/// `/XFA` (before `form` and `postamble`, as Designer orders them) if there's none of its name.
/// `/AcroForm` or `/XFA` is written anew (as `update` has it so far) only when `/XFA` changes;
/// if both are inline in the catalog, that fails with [`EditError::FormInCatalog`], as the
/// catalog is never changed (ADR 0008).
pub(crate) fn write(
    xref: &XRef,
    packets: &[(&str, &[u8])],
    next: &mut u32,
    update: &mut Update,
) -> Result<(), EditError> {
    let catalog = writer::current_dict(update, xref, xref.root_id()).ok_or(EditError::Damaged)?;
    let acroform_ref = match catalog.get(b"AcroForm") {
        Some(&Value::Ref(id)) => Some(id),
        _ => None,
    };
    let mut acroform = match (acroform_ref, catalog.get(b"AcroForm")) {
        (Some(id), _) => writer::current_dict(update, xref, id).ok_or(EditError::NoForm)?,
        (None, Some(Value::Dict(d))) => d.clone(),
        _ => return Err(EditError::NoForm),
    };
    let xfa_ref = match acroform.get(b"XFA") {
        Some(&Value::Ref(id)) => Some(id),
        _ => None,
    };
    let mut items = match (xfa_ref, acroform.get(b"XFA")) {
        (Some(id), _) => match update.get(id) {
            Some(Obj::Value(Value::Array(items))) => items.clone(),
            Some(_) => return Err(EditError::NoForm),
            None => match xref.get::<Array<'_>>(id) {
                Some(a) => a.raw_iter().map(|v| Value::from_hayro(&v)).collect(),
                None => return Err(EditError::NoForm),
            },
        },
        (None, Some(Value::Array(items))) => items.clone(),
        _ => return Err(EditError::NoForm),
    };
    // Pairs of a name and a stream, as `read` takes them.
    if items.is_empty() || items.len() % 2 != 0 {
        return Err(EditError::NoForm);
    }
    // A name written inline or as a reference to a string, as `read` resolves it.
    let name_at = |items: &[Value], i: usize| match items.get(i) {
        Some(Value::String(s)) => Some(text_string(s)),
        Some(&Value::Ref(id)) => xref.get::<PdfString<'_>>(id).map(|s| text_string(s.as_bytes())),
        _ => None,
    };
    let mut changed = false;
    for &(name, data) in packets {
        let mut dict = WDict::default();
        dict.set(b"Filter", Value::Name(b"FlateDecode".to_vec()));
        let stream = Obj::Stream { dict, data: miniz_oxide::deflate::compress_to_vec_zlib(data, 6) };
        let found = (0..items.len()).step_by(2).find(|&i| name_at(&items, i).as_deref() == Some(name));
        match found.and_then(|i| match items.get(i + 1) {
            Some(&Value::Ref(id)) => Some(id),
            _ => None,
        }) {
            Some(id) => update.set(id, stream),
            None => {
                let id = writer::alloc(next);
                update.set(id, stream);
                let before = |n: &str| match name {
                    "datasets" => n == "form" || n == "postamble",
                    _ => n == "postamble",
                };
                let at = (0..items.len())
                    .step_by(2)
                    .find(|&i| name_at(&items, i).is_some_and(|n| before(&n)))
                    .unwrap_or(items.len());
                match found {
                    // A name whose packet isn't a stream reference: the new stream in its place.
                    Some(i) => items[i + 1] = Value::Ref(id),
                    None => {
                        items.splice(at..at, [Value::String(name.as_bytes().to_vec()), Value::Ref(id)]);
                    }
                }
                changed = true;
            }
        }
    }
    if !changed {
        return Ok(());
    }
    match xfa_ref {
        Some(id) => update.set(id, Obj::Value(Value::Array(items))),
        None => {
            acroform.set(b"XFA", Value::Array(items));
            let id = acroform_ref.ok_or(EditError::FormInCatalog)?;
            update.set(id, Obj::Value(Value::Dict(acroform)));
        }
    }
    Ok(())
}

/// A dictionary entry, its reference resolved.
enum Entry<'a> {
    /// Not there, or `null` (which ISO 32000 counts as not there).
    Absent,
    /// A reference to no object.
    Dangling,
    Value(Object<'a>),
}

/// The entry `key` of `dict`.
fn entry<'a>(dict: &Dict<'a>, key: &[u8], xref: &'a XRef) -> Entry<'a> {
    match dict.get_raw::<Object<'a>>(key) {
        None => Entry::Absent,
        Some(raw) => match resolve(raw, xref) {
            None => Entry::Dangling,
            Some(Object::Null(_)) => Entry::Absent,
            Some(o) => Entry::Value(o),
        },
    }
}

/// `stream`'s decoded bytes; None if a filter isn't known (hayro skips those) or decoding fails.
fn decoded(stream: &Stream<'_>, xref: &XRef) -> Option<Vec<u8>> {
    let declared = match entry(stream.dict(), b"Filter", xref) {
        Entry::Absent => 0,
        Entry::Dangling => return None,
        Entry::Value(Object::Array(filters)) => filters.raw_iter().count(),
        Entry::Value(_) => 1,
    };
    (declared == stream.filters().len()).then_some(())?;
    stream.decoded_data().ok().map(|d| d.into_owned())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::links::tests::pdf_with;

    /// The packets of a document with catalog entries `catalog` and objects 7, 8... `objects`.
    fn of(catalog: &str, objects: &[&str]) -> Option<Result<FormPackets, FormPacketsError>> {
        pdf_with(catalog, objects, &[] as &[&str], 0).form_packets()
    }

    /// A form edit with datasets packet `datasets` and a form packet of its own.
    fn fill(datasets: &[u8]) -> crate::Edit {
        let form = std::sync::Arc::new(b"<form/>".to_vec());
        crate::Edit::FillForm { datasets: std::sync::Arc::new(datasets.to_vec()), form }
    }

    /// A stream object holding `data`.
    pub(crate) fn stream(data: &str) -> String {
        format!("<< /Length {} >>\nstream\n{data}\nendstream", data.len())
    }

    #[test]
    fn a_document_that_asks_to_be_laid_out_gives_its_packets_in_order() {
        let (t, d) = (stream("<template/>"), stream("<xfa:datasets/>"));
        let got =
            of("/NeedsRendering true /AcroForm << /Fields [] /XFA [(template) 7 0 R (datasets) 8 0 R] >>", &[&t, &d]);
        let packets = got.expect("asks to be laid out").expect("readable");
        assert_eq!(
            packets.packets,
            [("template".to_string(), b"<template/>".to_vec()), ("datasets".to_string(), b"<xfa:datasets/>".to_vec())]
        );
        assert_eq!(packets.get("datasets"), Some(&b"<xfa:datasets/>"[..]));
        assert_eq!(packets.get("form"), None);
    }

    #[test]
    fn packets_are_decoded() {
        let hex = "<< /Length 7 /Filter /ASCIIHexDecode >>\nstream\n3c612f3e\nendstream";
        let got = of("/NeedsRendering true /AcroForm << /XFA [(template) 7 0 R] >>", &[hex]);
        assert_eq!(got.unwrap().unwrap().get("template"), Some(&b"<a/>"[..]));
    }

    #[test]
    fn a_document_that_doesnt_ask_to_be_laid_out_has_none() {
        let t = stream("<template/>");
        assert_eq!(of("/AcroForm << /XFA [(template) 7 0 R] >>", &[&t]), None);
        assert_eq!(of("/NeedsRendering false /AcroForm << /XFA [(template) 7 0 R] >>", &[&t]), None);
    }

    #[test]
    fn packets_that_are_missing_in_one_piece_or_damaged_are_an_error() {
        let t = stream("<xdp:xdp/>");
        assert_eq!(of("/NeedsRendering true", &[]), Some(Err(FormPacketsError::Missing)));
        assert_eq!(of("/NeedsRendering true /AcroForm << /XFA null >>", &[]), Some(Err(FormPacketsError::Missing)));
        assert_eq!(of("/NeedsRendering true /AcroForm << /XFA 99 0 R >>", &[]), Some(Err(FormPacketsError::Damaged)));
        assert_eq!(
            of("/NeedsRendering true /AcroForm << /XFA 7 0 R >>", &[&t]),
            Some(Err(FormPacketsError::NotAnArray))
        );
        for xfa in ["[(template)]", "[(template) 99 0 R]", "[/template 7 0 R]", "(x)"] {
            let catalog = format!("/NeedsRendering true /AcroForm << /XFA {xfa} >>");
            assert_eq!(of(&catalog, &[&t]), Some(Err(FormPacketsError::Damaged)), "{xfa}");
        }
        let unknown_filter = "<< /Length 4 /Filter /NoSuchDecode >>\nstream\n<a/>\nendstream";
        let got = of("/NeedsRendering true /AcroForm << /XFA [(template) 7 0 R] >>", &[unknown_filter]);
        assert_eq!(got, Some(Err(FormPacketsError::Damaged)));
        let dangling_filter = "<< /Length 8 /Filter 99 0 R >>\nstream\n3c612f3e\nendstream";
        let got = of("/NeedsRendering true /AcroForm << /XFA [(template) 7 0 R] >>", &[dangling_filter]);
        assert_eq!(got, Some(Err(FormPacketsError::Damaged)));
    }

    #[test]
    fn a_fill_adds_a_datasets_packet_before_the_form_where_there_is_none() {
        let (t, f, post) = (stream("<template/>"), stream("<form/>"), stream("</xdp:xdp>"));
        let array = "[(template) 7 0 R (form) 8 0 R (postamble) 9 0 R]".to_string();
        let acroform = format!("<< /XFA {array} >>");
        for (catalog, objects) in [
            ("/NeedsRendering true /AcroForm << /XFA 10 0 R >>".to_string(), vec![&t, &f, &post, &array]),
            ("/NeedsRendering true /AcroForm 10 0 R".to_string(), vec![&t, &f, &post, &acroform]),
        ] {
            let objects: Vec<&str> = objects.iter().map(|o| o.as_str()).collect();
            let base = crate::links::tests::pdf_bytes_with(&catalog, &objects, &[] as &[&str], 0);
            let before = crate::Document::open(base.clone()).unwrap();
            assert!(before.form_packets().unwrap().unwrap().can_write(&["datasets"]), "{catalog}");
            let edit = fill(b"<data/>");
            let out = crate::apply_edits(&base, &[edit]).unwrap();
            let packets = crate::Document::open(out).unwrap().form_packets().unwrap().unwrap();
            let names: Vec<&str> = packets.packets.iter().map(|(n, _)| n.as_str()).collect();
            assert_eq!(names, ["template", "datasets", "form", "postamble"], "{catalog}");
            assert_eq!(packets.get("datasets"), Some(&b"<data/>"[..]));
        }
    }

    #[test]
    fn a_fill_writes_both_packets_as_new_versions_and_adds_a_form_where_there_is_none() {
        let (t, d, f, post) = (stream("<template/>"), stream("<old/>"), stream("<oldform/>"), stream("</xdp:xdp>"));
        let catalog = "/NeedsRendering true /AcroForm 11 0 R";
        let with_form = "<< /XFA [(template) 7 0 R (datasets) 8 0 R (form) 9 0 R (postamble) 10 0 R] >>";
        let base = crate::links::tests::pdf_bytes_with(catalog, &[&t, &d, &f, &post, with_form], &[] as &[&str], 0);
        let edit = crate::Edit::FillForm {
            datasets: std::sync::Arc::new(b"<new/>".to_vec()),
            form: std::sync::Arc::new(b"<form checksum=\"x\"/>".to_vec()),
        };
        let out = crate::apply_edits(&base, std::slice::from_ref(&edit)).unwrap();
        assert!(out.starts_with(&base), "an incremental update");
        let packets = crate::Document::open(out.clone()).unwrap().form_packets().unwrap().unwrap();
        assert_eq!(packets.get("datasets"), Some(&b"<new/>"[..]));
        assert_eq!(packets.get("form"), Some(&b"<form checksum=\"x\"/>"[..]));
        let tail = &out[base.len()..];
        assert!(!tail.windows(5).any(|w| w == b"/XFA "), "the /XFA array stays as it was");
        let without_form = "<< /XFA [(template) 7 0 R (datasets) 8 0 R (postamble) 10 0 R] >>";
        let base = crate::links::tests::pdf_bytes_with(catalog, &[&t, &d, &f, &post, without_form], &[] as &[&str], 0);
        let out = crate::apply_edits(&base, &[edit]).unwrap();
        let packets = crate::Document::open(out).unwrap().form_packets().unwrap().unwrap();
        let names: Vec<&str> = packets.packets.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["template", "datasets", "form", "postamble"]);
        assert_eq!(packets.get("form"), Some(&b"<form checksum=\"x\"/>"[..]));
    }

    #[test]
    fn a_fill_that_would_change_the_catalog_fails() {
        let (t, d) = (stream("<template/>"), stream("<old/>"));
        let catalog = "/NeedsRendering true /AcroForm << /XFA [(template) 7 0 R] >>";
        let base = crate::links::tests::pdf_bytes_with(catalog, &[&t], &[] as &[&str], 0);
        let packets = crate::Document::open(base.clone()).unwrap().form_packets().unwrap().unwrap();
        assert!(!packets.can_write(&["datasets"]), "a packet to add to the inline array");
        let edit = fill(b"<data/>");
        assert_eq!(crate::apply_edits(&base, &[edit]), Err(crate::EditError::FormInCatalog));
        let f = stream("<form/>");
        let catalog = "/NeedsRendering true /AcroForm << /XFA [(template) 7 0 R (datasets) 8 0 R (form) 9 0 R] >>";
        let base = crate::links::tests::pdf_bytes_with(catalog, &[&t, &d, &f], &[] as &[&str], 0);
        let packets = crate::Document::open(base.clone()).unwrap().form_packets().unwrap().unwrap();
        assert!(packets.can_write(&["datasets", "form"]), "those there already take a new version");
        let edit = fill(b"<new/>");
        assert!(crate::apply_edits(&base, &[edit]).is_ok());
    }

    #[test]
    fn a_fill_replaces_a_packet_whose_name_is_an_indirect_string() {
        let (t, d) = (stream("<template/>"), stream("<old/>"));
        let base = crate::links::tests::pdf_bytes_with(
            "/NeedsRendering true /AcroForm << /XFA [(template) 7 0 R 9 0 R 8 0 R (form) 10 0 R] >>",
            &[&t, &d, "(datasets)", &stream("<form/>")],
            &[] as &[&str],
            0,
        );
        let edit = fill(b"<new/>");
        let out = crate::apply_edits(&base, &[edit]).unwrap();
        let packets = crate::Document::open(out).unwrap().form_packets().unwrap().unwrap();
        assert_eq!(packets.packets.len(), 3, "no second datasets packet");
        assert_eq!(packets.get("datasets"), Some(&b"<new/>"[..]));
    }

    #[test]
    fn a_fill_on_a_damaged_xfa_array_fails_without_a_panic() {
        let t = stream("<template/>");
        let base = crate::links::tests::pdf_bytes_with(
            "/NeedsRendering true /AcroForm << /XFA [(template) 7 0 R (datasets)] >>",
            &[&t],
            &[] as &[&str],
            0,
        );
        let edit = fill(b"<new/>");
        assert_eq!(crate::apply_edits(&base, &[edit]), Err(crate::EditError::NoForm));
    }

    #[test]
    fn a_fill_on_a_document_without_a_form_fails() {
        let base = crate::links::tests::pdf_bytes_with("", &[], &[] as &[&str], 0);
        let edit = fill(b"<data/>");
        assert_eq!(crate::apply_edits(&base, &[edit]), Err(crate::EditError::NoForm));
    }

    #[test]
    fn a_null_filter_is_no_filter() {
        let plain = "<< /Length 4 /Filter null >>\nstream\n<a/>\nendstream";
        let got = of("/NeedsRendering true /AcroForm << /XFA [(template) 7 0 R] >>", &[plain]);
        assert_eq!(got.unwrap().unwrap().get("template"), Some(&b"<a/>"[..]));
    }
}
