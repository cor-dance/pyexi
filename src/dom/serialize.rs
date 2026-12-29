//! `toxml()` and `toprettyxml()`.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use exi::chars::is_restricted_char;
use exi::dom::{Document, NodeId, NodeKind};
use exi::xml::{PrefixPolicy, XmlWriter, XmlWriterConfig};

use crate::sax::host::Encoder;
use crate::value::{ExiPyVal, PyError, PyResult};

use super::inner::{DomNodeHandle, qname_of};

/// Text as XML writes it. A parser would turn a bare CR into LF, and in
/// XML 1.1 other line ends too.
fn escaped(text: &str, xml11: bool) -> String {
    let text = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\r', "&#13;");
    let special =
        |c| is_restricted_char(c) || matches!(c, '\u{85}' | '\u{2028}');
    if !xml11 || !text.contains(special) {
        return text;
    }
    let mut out = String::new();
    for c in text.chars() {
        match special(c) {
            true => out += &format!("&#{};", u32::from(c)),
            false => out.push(c),
        }
    }
    out
}

/// The value of an attribute, to go between double quotes.
fn escaped_value(value: &str, xml11: bool) -> String {
    escaped(value, xml11)
        .replace('"', "&quot;")
        .replace('\t', "&#9;")
        .replace('\n', "&#10;")
}

/// A document or the subtree at `id` as XML text without a declaration.
pub(super) fn to_xml(
    doc: &Document<'static>,
    id: NodeId,
    xml11: bool,
) -> exi::Result<String> {
    let config = XmlWriterConfig::new().xml_1_1(xml11);
    let octets = match doc.kind(id) {
        NodeKind::Document => doc.write_xml(config)?,
        // `XmlWriter` takes text only inside an element.
        NodeKind::Text => return Ok(escaped(&doc.content(id), xml11)),
        _ => {
            let config =
                config.prefixes(PrefixPolicy::FromEvents).fragment(true);
            let mut w = XmlWriter::new(Vec::new(), config);
            exi::transcode(&mut doc.subtree_events(id), &mut w)?;
            w.into_sink()
        }
    };
    let xml = String::from_utf8_lossy(&octets);
    // libexi always declares XML 1.1.
    let body = xml.strip_prefix(DECLARATION_1_1).filter(|_| xml11);
    Ok(body.unwrap_or(&xml).into())
}

const DECLARATION_1_1: &str = "<?xml version=\"1.1\" encoding=\"UTF-8\"?>";

/// The number of the XML version.
fn number(xml11: bool) -> &'static str {
    if xml11 { "1.1" } else { "1.0" }
}

/// An XML declaration.
pub(super) fn declaration(xml11: bool, encoding: Option<&str>) -> String {
    let encoding =
        encoding.map_or(String::new(), |e| format!(" encoding=\"{e}\""));
    format!("<?xml version=\"{}\"{encoding} ?>", number(xml11))
}

/// Writes indented XML as `xml.dom.minidom` does, except that blank
/// text between elements is left out.
struct Pretty<'a> {
    doc: &'a Document<'static>,
    indent: &'a str,
    newl: &'a str,
    xml11: bool,
    out: String,
}

impl Pretty<'_> {
    fn declaration(&mut self, encoding: Option<&str>) {
        self.out += &declaration(self.xml11, encoding);
        self.out += self.newl;
    }

    /// One line at `depth`.
    fn line(&mut self, depth: usize, parts: &[&str]) {
        self.out += &self.indent.repeat(depth);
        self.out.extend(parts.iter().copied());
        self.out += self.newl;
    }

    fn node(&mut self, id: NodeId, depth: usize) {
        let doc = self.doc;
        match doc.kind(id) {
            NodeKind::Document => {
                doc.children(id).for_each(|k| self.node(k, 0));
            }
            NodeKind::Element => self.element(id, depth),
            NodeKind::Text => {
                self.line(depth, &[&escaped(&doc.content(id), self.xml11)]);
            }
            NodeKind::Comment => {
                self.line(depth, &["<!--", &doc.content(id), "-->"]);
            }
            NodeKind::ProcessingInstruction => {
                let data = doc.content(id);
                let space = if data.is_empty() { "" } else { " " };
                self.line(
                    depth,
                    &["<?", doc.node_name(id), space, &data, "?>"],
                );
            }
            NodeKind::Doctype => {
                self.line(
                    depth,
                    &[&to_xml(doc, id, self.xml11).unwrap_or_default()],
                );
            }
            _ => {}
        }
    }

    fn element(&mut self, id: NodeId, depth: usize) {
        let doc = self.doc;
        let name = qname_of(doc, id);
        let mut tag = format!("<{name}");
        for (prefix, uri) in doc.namespaces(id) {
            let uri = escaped_value(uri, self.xml11);
            tag += &match prefix {
                Some(p) => format!(" xmlns:{p}=\"{uri}\""),
                None => format!(" xmlns=\"{uri}\""),
            };
        }
        for a in doc.attributes(id) {
            let value = escaped_value(&doc.content(a), self.xml11);
            tag += &format!(" {}=\"{value}\"", qname_of(doc, a));
        }
        let kids: Vec<NodeId> = doc.children(id).collect();
        match kids[..] {
            [] => self.line(depth, &[&tag, "/>"]),
            [only] if doc.kind(only) == NodeKind::Text => {
                let text = escaped(&doc.content(only), self.xml11);
                self.line(depth, &[&tag, ">", &text, "</", &name, ">"]);
            }
            _ => {
                self.line(depth, &[&tag, ">"]);
                for k in kids {
                    if doc.kind(k) != NodeKind::Text || !doc.is_blank(k) {
                        self.node(k, depth + 1);
                    }
                }
                self.line(depth, &["</", &name, ">"]);
            }
        }
    }
}

/// `xml` as `bytes` in an encoding that Python knows.
fn encoded(xml: String, encoding: &str) -> PyResult {
    match Encoder::new(encoding)? {
        Some(encoder) => encoder.encode(&xml, true),
        None => Ok(ExiPyVal::bytes(xml.into_bytes())),
    }
}

pub(super) fn toxml(
    h: &DomNodeHandle,
    [encoding]: &[ExiPyVal; 1],
) -> PyResult {
    let encoding = match encoding.given() {
        Some(v) if v.as_bytes().is_none() => {
            return Err(PyError::type_error(c"encoding must be str or None"));
        }
        v => v.and_then(ExiPyVal::as_utf8),
    };
    let xml11 = h.is_xml11();
    let xml = if h.is_fragment(h.node) {
        let doc = h.tree();
        doc.children(h.node)
            .map(|k| to_xml(&doc, k, xml11))
            .collect::<Result<_, _>>()?
    } else {
        to_xml(&h.tree(), h.node, xml11)?
    };
    // Without a declaration it would be XML 1.0.
    let is_declared = encoding.is_some() || xml11;
    let mut out = String::new();
    if is_declared && h.kind() == NodeKind::Document {
        out = declaration(xml11, encoding);
    }
    out += &xml;
    match encoding {
        Some(encoding) => encoded(out, encoding),
        None => Ok(out.into()),
    }
}

pub(super) fn toprettyxml(
    h: &DomNodeHandle,
    [indent, newl, encoding]: &[ExiPyVal; 3],
) -> PyResult {
    let encoding = encoding.as_utf8();
    let out = {
        let doc = h.tree();
        let mut pretty = Pretty {
            doc: &doc,
            indent: indent.as_utf8().unwrap_or("\t"),
            newl: newl.as_utf8().unwrap_or("\n"),
            xml11: h.is_xml11(),
            out: String::new(),
        };
        if doc.kind(h.node) == NodeKind::Document {
            pretty.declaration(encoding);
        }
        if h.is_fragment(h.node) {
            doc.children(h.node).for_each(|k| pretty.node(k, 0));
        } else {
            pretty.node(h.node, 0);
        }
        pretty.out
    };
    match encoding {
        Some(encoding) => encoded(out, encoding),
        None => Ok(out.into()),
    }
}
