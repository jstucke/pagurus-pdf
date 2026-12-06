//! The form state's checksum: Base64(SHA-1(N(template) ∥ N(datasets))), where N is PDFium's
//! normalization of an XML packet (its SAX handler in `xfa_checksum.cpp`; ADR 0008). Reader
//! applies a form packet only if its checksum matches the template and data it opens with.
//!
//! N is written here as a small byte-level tokenizer, not on top of an XML library, so it sees
//! exactly the bytes in the file. It follows the Python port the checksum was found with
//! (kept with the local analysis of the first target form; it reproduces three checksums from
//! real forms), token for token:
//! - a start tag becomes `<name a="1" b="2">`: attributes in double quotes, one space before
//!   each, nothing else; an empty element `<name/>` becomes `<name></name>`;
//! - an end tag becomes `</name>`;
//! - text inside the root element stays as it is, except `&apos;` and `&quot;`, which become
//!   `'` and `"` (in attribute values too); other references stay raw. Text of whitespace only
//!   (bytes up to 0x20) right before a start tag or a processing instruction is dropped; before
//!   an end tag or a comment it stays. Text outside the root element is dropped;
//! - a processing instruction becomes `<?target` then its leading attributes as in a start tag,
//!   a space, the rest and `?>`;
//! - a comment stays as it is, CDATA inside the root element too; `<!DOCTYPE …>` and other
//!   declarations are dropped;
//! - a `<` that starts none of these is text.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha1::{Digest, Sha1};

/// Base64(SHA-1(N(`template`) ∥ N(`datasets`))): the checksum a form packet must carry to be
/// applied to this template and data. Both are a packet's decoded stream bytes.
pub fn checksum(template: &[u8], datasets: &[u8]) -> String {
    TemplateDigest::new(template).checksum(datasets)
}

/// N(template) hashed once, for the checksums of a form's data as it changes (a template may
/// be a few hundred kilobytes).
#[derive(Debug, Clone)]
pub(crate) struct TemplateDigest(Sha1);

impl TemplateDigest {
    pub(crate) fn new(template: &[u8]) -> TemplateDigest {
        let mut sha = Sha1::new();
        normalize(template, &mut |b| sha.update(b));
        TemplateDigest(sha)
    }

    /// [`checksum`] of the template and `datasets`.
    pub(crate) fn checksum(&self, datasets: &[u8]) -> String {
        let mut sha = self.0.clone();
        normalize(datasets, &mut |b| sha.update(b));
        STANDARD.encode(sha.finalize())
    }
}

/// One markup token, as N reads it.
enum Token<'a> {
    Comment(&'a [u8]),
    CData(&'a [u8]),
    Declaration,
    /// A processing instruction's body, between `<?` and `?>`.
    Instruction(&'a [u8]),
    End(&'a [u8]),
    Start {
        name: &'a [u8],
        attributes: Vec<(&'a [u8], &'a [u8])>,
        empty: bool,
    },
}

/// Hands N(`xml`) to `sink`, in the pieces PDFium hashes.
pub(crate) fn normalize(xml: &[u8], sink: &mut dyn FnMut(&[u8])) {
    let mut out = Pending { buf: Vec::new(), sink };
    let mut depth: i64 = 0;
    // Where the text before the next token starts, and where to look for that token.
    let (mut text_start, mut at) = (0, 0);
    while let Some(lt) = find(xml, at, b"<") {
        let Some((token, end)) = token(xml, lt) else {
            at = lt + 1;
            continue;
        };
        let text = &xml[text_start..lt];
        if !text.is_empty() && depth > 0 {
            convert(text, &mut out.buf);
        }
        match token {
            Token::Comment(c) => {
                out.push(&[b"<!--", c, b"-->"]);
                out.flush(false);
            }
            Token::CData(c) => {
                if depth > 0 {
                    out.push(&[b"<![CDATA[", c, b"]]>"]);
                }
            }
            Token::Declaration => {}
            Token::Instruction(body) => {
                out.flush(true);
                let target_end = body.iter().position(|&b| is_space(b)).unwrap_or(body.len());
                let mut rest = skip_space(body, target_end);
                out.push(&[b"<?", &body[..target_end]]);
                while let Some((name, value, end)) = attribute(body, rest, NAME_STOPS_INSTRUCTION) {
                    push_attribute(&mut out.buf, name, value);
                    rest = skip_space(body, end);
                }
                out.push(&[b" ", &body[rest..], b"?>"]);
                out.flush(false);
            }
            Token::End(name) => {
                out.push(&[b"</", name, b">"]);
                out.flush(false);
                depth -= 1;
            }
            Token::Start { name, attributes, empty } => {
                out.flush(true);
                out.push(&[b"<", name]);
                for (name, value) in attributes {
                    push_attribute(&mut out.buf, name, value);
                }
                if empty {
                    out.push(&[b"></", name, b">"]);
                } else {
                    out.push(&[b">"]);
                    depth += 1;
                }
                out.flush(false);
            }
        }
        (text_start, at) = (end, end);
    }
    // What's left at the end (text after the last token) is never hashed.
}

/// The bytes waiting to go to the sink.
struct Pending<'s> {
    buf: Vec<u8>,
    sink: &'s mut dyn FnMut(&[u8]),
}

impl Pending<'_> {
    fn push(&mut self, parts: &[&[u8]]) {
        for p in parts {
            self.buf.extend_from_slice(p);
        }
    }

    /// Hands the waiting bytes on and drops them, unless `skip_space` and they're whitespace
    /// only, which drops them unhashed.
    fn flush(&mut self, skip_space: bool) {
        if !self.buf.is_empty() && (!skip_space || self.buf.iter().any(|&b| b > 0x20)) {
            (self.sink)(&self.buf);
        }
        self.buf.clear();
    }
}

/// ` name="value"`, the value converted.
fn push_attribute(buf: &mut Vec<u8>, name: &[u8], value: &[u8]) {
    buf.push(b' ');
    buf.extend_from_slice(name);
    buf.extend_from_slice(b"=\"");
    convert(value, buf);
    buf.push(b'"');
}

/// `text` with `&apos;` and `&quot;` replaced, as PDFium's parse mode converts only these two.
fn convert(text: &[u8], buf: &mut Vec<u8>) {
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(b"&apos;") {
            buf.push(b'\'');
            i += 6;
        } else if text[i..].starts_with(b"&quot;") {
            buf.push(b'"');
            i += 6;
        } else {
            buf.push(text[i]);
            i += 1;
        }
    }
}

/// The token starting with the `<` at `lt`, and where it ends; None if that `<` starts none.
fn token(xml: &[u8], lt: usize) -> Option<(Token<'_>, usize)> {
    let rest = &xml[lt..];
    if rest.starts_with(b"<!--")
        && let Some(end) = find(xml, lt + 4, b"-->")
    {
        return Some((Token::Comment(&xml[lt + 4..end]), end + 3));
    }
    if rest.starts_with(b"<![CDATA[")
        && let Some(end) = find(xml, lt + 9, b"]]>")
    {
        return Some((Token::CData(&xml[lt + 9..end]), end + 3));
    }
    if rest.starts_with(b"<!") {
        // Without a `>` after it, nothing else can match either.
        return find(xml, lt + 2, b">").map(|end| (Token::Declaration, end + 1));
    }
    if rest.starts_with(b"<?") {
        return find(xml, lt + 2, b"?>").map(|end| (Token::Instruction(&xml[lt + 2..end]), end + 2));
    }
    if rest.starts_with(b"</") {
        let start = skip_space(xml, lt + 2);
        let end = run(xml, start, |b| !is_space(b) && b != b'>');
        let close = skip_space(xml, end);
        return (end > start && xml.get(close) == Some(&b'>')).then(|| (Token::End(&xml[start..end]), close + 1));
    }
    let name_end = run(xml, lt + 1, |b| !is_space(b) && !b"/>?".contains(&b));
    if name_end == lt + 1 {
        return None;
    }
    let mut attributes = Vec::new();
    let mut at = name_end;
    loop {
        let start = skip_space(xml, at);
        if start == at {
            break;
        }
        let Some((name, value, end)) = attribute(xml, start, NAME_STOPS_TAG) else { break };
        attributes.push((name, value));
        at = end;
    }
    let mut close = skip_space(xml, at);
    let empty = xml.get(close) == Some(&b'/');
    if empty {
        close += 1;
    }
    (xml.get(close) == Some(&b'>'))
        .then(|| (Token::Start { name: &xml[lt + 1..name_end], attributes, empty }, close + 1))
}

/// Bytes that end an attribute's name in a tag, and in a processing instruction.
const NAME_STOPS_TAG: &[u8] = b"=/>";
const NAME_STOPS_INSTRUCTION: &[u8] = b"=/>?";

/// The attribute `name = "value"` (or in single quotes) at `start` of `xml`: its name, value
/// and where it ends. A name ends at whitespace or one of `stops`.
fn attribute<'a>(xml: &'a [u8], start: usize, stops: &[u8]) -> Option<(&'a [u8], &'a [u8], usize)> {
    let name_end = run(xml, start, |b| !is_space(b) && !stops.contains(&b));
    if name_end == start {
        return None;
    }
    let eq = skip_space(xml, name_end);
    if xml.get(eq) != Some(&b'=') {
        return None;
    }
    let open = skip_space(xml, eq + 1);
    let quote = *xml.get(open).filter(|&&q| q == b'"' || q == b'\'')?;
    let close = xml[open + 1..].iter().position(|&b| b == quote)? + open + 1;
    Some((&xml[start..name_end], &xml[open + 1..close], close + 1))
}

/// Python's `\s` on bytes.
fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

fn skip_space(xml: &[u8], at: usize) -> usize {
    run(xml, at, is_space)
}

/// The end of the run of bytes from `at` for which `keep` holds.
fn run(xml: &[u8], at: usize, keep: impl Fn(u8) -> bool) -> usize {
    at + xml[at.min(xml.len())..].iter().take_while(|&&b| keep(b)).count()
}

/// Where `needle` next occurs in `xml` at or after `from`.
fn find(xml: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    xml.get(from..)?.windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What N makes of `xml`, as text, with `|` between the pieces hashed.
    fn normalized(xml: &str) -> String {
        let mut pieces = Vec::new();
        normalize(xml.as_bytes(), &mut |b| pieces.push(String::from_utf8(b.to_vec()).unwrap()));
        pieces.join("|")
    }

    #[test]
    fn start_tags_get_double_quotes_and_one_space_per_attribute() {
        assert_eq!(normalized("<a  x = 'one'\n y=\"two\" >t</a >"), "<a x=\"one\" y=\"two\">|t</a>");
    }

    #[test]
    fn an_empty_element_gets_an_end_tag() {
        assert_eq!(normalized("<a><b x='1' /></a>"), "<a>|<b x=\"1\"></b>|</a>");
    }

    #[test]
    fn whitespace_only_text_before_a_start_tag_is_dropped_but_kept_before_an_end_tag() {
        assert_eq!(normalized("<a>\n  <b>x</b>\n  </a>"), "<a>|<b>|x</b>|\n  </a>");
    }

    #[test]
    fn text_before_a_start_tag_is_kept_if_not_whitespace_only() {
        assert_eq!(normalized("<a> x <b/></a>"), "<a>| x |<b></b>|</a>");
    }

    #[test]
    fn apos_and_quot_are_converted_other_references_stay_raw() {
        assert_eq!(
            normalized("<a t='&apos;&quot;&amp;'>&apos;&quot;&amp;&lt;&gt;&#65;</a>"),
            "<a t=\"'\"&amp;\">|'\"&amp;&lt;&gt;&#65;</a>"
        );
    }

    #[test]
    fn text_outside_the_root_element_is_dropped() {
        assert_eq!(normalized("before<a>in</a>after"), "<a>|in</a>");
    }

    #[test]
    fn a_processing_instruction_keeps_its_attributes_then_a_space_and_the_rest() {
        assert_eq!(
            normalized("<?xml version='1.0' encoding=\"UTF-8\"?><a/>"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\" ?>|<a></a>"
        );
        assert_eq!(normalized("<a><?templateDesigner expand 1?></a>"), "<a>|<?templateDesigner expand 1?>|</a>");
    }

    #[test]
    fn whitespace_before_a_processing_instruction_is_dropped() {
        assert_eq!(normalized("<a>\n<?pi x?></a>"), "<a>|<?pi x?>|</a>");
    }

    #[test]
    fn comments_stay_and_take_the_text_before_them_along() {
        assert_eq!(normalized("<!--top--><a>x<!-- c --></a>"), "<!--top-->|<a>|x<!-- c -->|</a>");
    }

    #[test]
    fn cdata_inside_the_root_stays_and_goes_with_the_next_piece() {
        assert_eq!(normalized("<![CDATA[out]]><a><![CDATA[<in>]]></a>"), "<a>|<![CDATA[<in>]]></a>");
    }

    #[test]
    fn declarations_are_dropped() {
        assert_eq!(normalized("<!DOCTYPE a><a>x</a>"), "<a>|x</a>");
    }

    #[test]
    fn a_lone_less_than_sign_is_text() {
        assert_eq!(normalized("<a>1 < 2 <b x=1>3</a>"), "<a>|1 < 2 <b x=1>3</a>");
    }

    #[test]
    fn the_checksum_hashes_the_template_then_the_data() {
        // SHA-1 of `<t></t><d></d>`: printf '<t></t><d></d>' | sha1sum | xxd -r -p | base64
        assert_eq!(checksum(b"<t/>", b"<d/>"), "R8eDuNgg0dCkMy6qjNko7XcevOA=");
    }
}
