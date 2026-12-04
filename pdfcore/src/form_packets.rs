//! A dynamic form's packets: a catalog with `/NeedsRendering true` asks the reader to lay the
//! form out from the XML packets in `/AcroForm /XFA` (`template`, `datasets`, `form`, …)
//! instead of drawing the pages it stores (ADR 0008). Only the packets are read here; the
//! `xfa` crate makes a form of them.

use std::fmt;

use hayro::hayro_syntax::object::{Array, Dict, Object, Stream, String as PdfString};
use hayro::hayro_syntax::xref::XRef;

use crate::objects::resolve;
use crate::text_string::text_string;

/// The packets of a dynamic form, in the order of its `/XFA` array: each one's name and its
/// decoded stream bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormPackets {
    /// Each packet's name (`template`, `datasets`, …) and decoded bytes.
    pub packets: Vec<(String, Vec<u8>)>,
}

impl FormPackets {
    /// The bytes of the first packet named `name` (`template`, `datasets`, `form`, `localeSet`).
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.packets.iter().find(|(n, _)| n == name).map(|(_, b)| b.as_slice())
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

/// The packets of the document whose cross-reference data is `xref`: None unless its catalog
/// has `/NeedsRendering true`.
pub(crate) fn read(xref: &XRef) -> Option<Result<FormPackets, FormPacketsError>> {
    let catalog = xref.get::<Dict<'_>>(xref.root_id())?;
    if catalog.get::<bool>(b"NeedsRendering") != Some(true) {
        return None;
    }
    let xfa = catalog.get::<Dict<'_>>(b"AcroForm").and_then(|f| f.get::<Object<'_>>(b"XFA"));
    Some(match xfa {
        None => Err(FormPacketsError::Missing),
        Some(Object::Stream(_)) => Err(FormPacketsError::NotAnArray),
        Some(Object::Array(array)) => packets(&array, xref),
        Some(_) => Err(FormPacketsError::Damaged),
    })
}

/// The packets in `/XFA` array `array`: pairs of a name and a stream.
fn packets(array: &Array<'_>, xref: &XRef) -> Result<FormPackets, FormPacketsError> {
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
            let data = decoded(&stream).ok_or(FormPacketsError::Damaged)?;
            Ok((text_string(name.as_bytes()), data))
        })
        .collect::<Result<_, _>>()?;
    Ok(FormPackets { packets })
}

/// `stream`'s decoded bytes; None if a filter isn't known (hayro skips those) or decoding fails.
fn decoded(stream: &Stream<'_>) -> Option<Vec<u8>> {
    let declared = match stream.dict().get::<Object<'_>>(b"Filter") {
        None => 0,
        Some(Object::Array(filters)) => filters.raw_iter().count(),
        Some(_) => 1,
    };
    (declared == stream.filters().len()).then_some(())?;
    stream.decoded_data().ok().map(|d| d.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::tests::pdf_with;

    /// The packets of a document with catalog entries `catalog` and objects 7, 8... `objects`.
    fn of(catalog: &str, objects: &[&str]) -> Option<Result<FormPackets, FormPacketsError>> {
        pdf_with(catalog, objects, &[] as &[&str], 0).form_packets()
    }

    /// A stream object holding `data`.
    fn stream(data: &str) -> String {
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
    }
}
