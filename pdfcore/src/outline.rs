//! The outline (see the glossary): the document's table of contents, as a tree of entries, each
//! with a title and what choosing it does.

use std::collections::HashSet;

use hayro::hayro_syntax::object::{Dict, ObjectIdentifier, String as PdfString};

use crate::links::{Action, Resolver};
use crate::text_string::text_string;

/// How deep the outline may go: real ones have a handful of levels.
const MAX_DEPTH: usize = 64;

/// An entry of the outline.
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineEntry {
    /// Its title, decoded from the document's text string.
    pub title: String,
    /// Its entries show when the document opens (the sign of its `/Count`).
    pub open: bool,
    /// What choosing it does; None for an entry that leads nowhere the viewer follows.
    pub action: Option<Action>,
    /// The entries under it.
    pub children: Vec<OutlineEntry>,
}

/// The outline's top-level entries, through `resolver` (whose catalog has the outline).
pub(crate) fn read(resolver: &Resolver<'_>) -> Vec<OutlineEntry> {
    let first = resolver
        .catalog
        .as_ref()
        .and_then(|c| c.get::<Dict<'_>>(b"Outlines"))
        .and_then(|o| o.get::<Dict<'_>>(b"First"));
    entries(resolver, first, 0, &mut HashSet::new())
}

/// Item `first` and the items after it (`/Next`), with theirs under them (`/First`), `depth`
/// levels down. `seen` holds the items already read, so an outline that loops ends.
fn entries<'a>(
    resolver: &Resolver<'a>,
    first: Option<Dict<'a>>,
    depth: usize,
    seen: &mut HashSet<ObjectIdentifier>,
) -> Vec<OutlineEntry> {
    let mut out = Vec::new();
    let mut item = first;
    while let Some(d) = item {
        if depth > MAX_DEPTH || d.obj_id().is_some_and(|id| !seen.insert(id)) {
            break;
        }
        out.push(OutlineEntry {
            title: d.get::<PdfString<'_>>(b"Title").map(|t| title(&text_string(t.as_bytes()))).unwrap_or_default(),
            open: d.get::<i64>(b"Count").is_some_and(|n| n > 0),
            action: resolver.action(&d),
            children: entries(resolver, d.get::<Dict<'a>>(b"First"), depth + 1, seen),
        });
        item = d.get::<Dict<'a>>(b"Next");
    }
    out
}

/// Every item of the outline whose root is `outlines`, each once, as far down as [`MAX_DEPTH`].
pub(crate) fn items<'a>(outlines: &Dict<'a>) -> Vec<Dict<'a>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    // Items still to visit, with their depth.
    let mut todo: Vec<(Dict<'a>, usize)> = outlines.get::<Dict<'a>>(b"First").map(|d| (d, 0)).into_iter().collect();
    while let Some((d, depth)) = todo.pop() {
        if depth > MAX_DEPTH || d.obj_id().is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        if let Some(next) = d.get::<Dict<'a>>(b"Next") {
            todo.push((next, depth));
        }
        if let Some(first) = d.get::<Dict<'a>>(b"First") {
            todo.push((first, depth + 1));
        }
        out.push(d);
    }
    out
}

/// A title on one line: line breaks and other control characters become spaces, and the spaces
/// around it go.
fn title(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;

    fn fixture() -> Document {
        open("viewer-test.pdf")
    }

    fn open(name: &str) -> Document {
        let bytes =
            std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures").join(name)).unwrap();
        Document::open(std::sync::Arc::new(bytes)).unwrap()
    }

    /// Each entry as "depth title open page", depth first.
    fn rows(entries: &[OutlineEntry], depth: usize, out: &mut Vec<String>) {
        for e in entries {
            let page = match &e.action {
                Some(Action::Jump(d)) => format!("page {}", d.page + 1),
                Some(Action::Open(a)) => a.as_str().to_string(),
                None => "nowhere".into(),
            };
            out.push(format!("{depth} {} {} {page}", e.title, if e.open { "open" } else { "closed" }));
            rows(&e.children, depth + 1, out);
        }
    }

    fn outline_rows(doc: &Document) -> Vec<String> {
        let mut out = Vec::new();
        rows(&doc.outline(), 0, &mut out);
        out
    }

    #[test]
    fn the_fixtures_outline_has_its_titles_in_order_with_their_levels_open_flags_and_places() {
        assert_eq!(
            outline_rows(&fixture()),
            [
                "0 Viewer Test Document open page 1",
                "1 1 Introduction closed page 1",
                "0 2 Second Page closed page 2",
                "1 Copying across pages keeps the order the pages come in closed page 2",
                "0 Appendix open nowhere",
                "1 3 Conclusions closed page 3",
                "1 The project on the web closed https://example.com/pagurus-pdf",
            ]
        );
    }

    /// A document whose outline's items are `items` (objects 8, 9, ...; object 7 is the
    /// outline's root, with the first as `/First`), with `catalog` added to the catalog. `{p2}`
    /// stands for the second page.
    fn pdf_with_outline(catalog: &str, items: &[&str]) -> Document {
        let mut objects = vec!["<< /Type /Outlines /First 8 0 R >>"];
        objects.extend(items);
        crate::links::tests::pdf_with(&format!("/Outlines 7 0 R {catalog}"), &objects, &[] as &[&str], 0)
    }

    fn titles(entries: &[OutlineEntry]) -> Vec<String> {
        entries.iter().map(|e| e.title.clone()).collect()
    }

    #[test]
    fn titles_are_read_as_text_strings_on_one_line() {
        let euro = crate::links::tests::utf16("Größe € 漢字");
        let doc = pdf_with_outline(
            "",
            &[
                &format!("<< /Title {euro} /Next 9 0 R >>"),
                // PDFDocEncoding: 0x80 is a bullet, 0xE9 an e with an acute.
                "<< /Title <8020436166E9> /Next 10 0 R >>",
                "<< /Title (  Two\nlines  ) /Next 11 0 R >>",
                "<< >>",
            ],
        );
        assert_eq!(titles(&doc.outline()), ["Größe € 漢字", "\u{2022} Café", "Two lines", ""]);
    }

    #[test]
    fn a_document_without_an_outline_has_none() {
        let doc = crate::links::tests::pdf_with("", &[], &[] as &[&str], 0);
        assert!(doc.outline().is_empty());
        assert!(!doc.opens_with_outline());
    }

    #[test]
    fn page_mode_use_outlines_asks_for_the_outline() {
        assert!(pdf_with_outline("/PageMode /UseOutlines", &["<< /Title (A) >>"]).opens_with_outline());
        assert!(!pdf_with_outline("/PageMode /UseThumbs", &["<< /Title (A) >>"]).opens_with_outline());
        assert!(!fixture().opens_with_outline());
        let asks = open("viewer-test-outline-open.pdf");
        assert!(asks.opens_with_outline());
        assert_eq!(titles(&asks.outline()), ["Opens with its outline"]);
    }

    #[test]
    fn the_sign_of_count_says_whether_an_entry_starts_open() {
        let doc = pdf_with_outline(
            "",
            &[
                "<< /Title (Open) /First 11 0 R /Count 1 /Next 9 0 R >>",
                "<< /Title (Closed) /First 12 0 R /Count -1 /Next 10 0 R >>",
                "<< /Title (No count) /First 13 0 R >>",
                "<< /Title (a) >>",
                "<< /Title (b) >>",
                "<< /Title (c) >>",
            ],
        );
        let open: Vec<bool> = doc.outline().iter().map(|e| e.open).collect();
        assert_eq!(open, [true, false, false]);
        assert!(doc.outline().iter().all(|e| e.children.len() == 1));
    }

    #[test]
    fn entries_lead_to_a_destination_a_web_address_or_nowhere() {
        let doc = pdf_with_outline(
            "",
            &[
                "<< /Title (Dest) /Dest [{p2} /XYZ 0 792 0] /Next 9 0 R >>",
                "<< /Title (GoTo) /A << /S /GoTo /D [{p2} /Fit] >> /Next 10 0 R >>",
                "<< /Title (Launch) /A << /S /Launch /F (x) >> /Next 11 0 R >>",
                "<< /Title (Broken) /Dest [99 0 R /Fit] /Next 12 0 R >>",
                "<< /Title (Web) /A << /S /URI /URI (https://example.com/a) >> /Next 13 0 R >>",
                "<< /Title (Mail) /A << /S /URI /URI (mailto:someone@example.com) >> /Next 14 0 R >>",
                "<< /Title (Script) /A << /S /URI /URI (javascript:app.alert\\(1\\)) >> /Next 15 0 R >>",
                "<< /Title (File) /A << /S /URI /URI (file:///etc/passwd) >> >>",
            ],
        );
        let leads: Vec<Option<String>> = doc
            .outline()
            .iter()
            .map(|e| match &e.action {
                Some(Action::Jump(d)) => Some(format!("page {}", d.page + 1)),
                Some(Action::Open(a)) => Some(a.as_str().to_string()),
                None => None,
            })
            .collect();
        // Web addresses go through the same check as links': http, https and mailto only.
        assert_eq!(
            leads,
            [
                Some("page 2".into()),
                Some("page 2".into()),
                None,
                None,
                Some("https://example.com/a".into()),
                Some("mailto:someone@example.com".into()),
                None,
                None
            ]
        );
    }

    #[test]
    fn an_outline_that_loops_ends() {
        // B's next is A again, and C's first child is its own parent A.
        let doc = pdf_with_outline(
            "",
            &[
                "<< /Title (A) /Next 9 0 R /First 10 0 R /Count 1 >>",
                "<< /Title (B) /Next 8 0 R >>",
                "<< /Title (C) /First 8 0 R /Count 1 >>",
            ],
        );
        let outline = doc.outline();
        assert_eq!(titles(&outline), ["A", "B"]);
        assert_eq!(titles(&outline[0].children), ["C"]);
        assert!(outline[0].children[0].children.is_empty());
    }

    #[test]
    fn a_very_deep_outline_stops_going_down() {
        // A chain of 200 levels, each the only entry under the one above.
        let items: Vec<String> =
            (0..200).map(|k| format!("<< /Title (L{k}) /First {} 0 R /Count 1 >>", 9 + k)).collect();
        let items: Vec<&str> = items.iter().map(String::as_str).collect();
        let doc = pdf_with_outline("", &items);
        let mut depth = 0;
        let mut level = doc.outline();
        while let Some(e) = level.first() {
            depth += 1;
            level = e.children.clone();
        }
        assert_eq!(depth, MAX_DEPTH + 1);
    }
}
