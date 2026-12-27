use alloc::format;
use alloc::string::String;
use core::ffi::CStr;

use exi::coding::Sink;
use exi::xml::{PrefixPolicy, XmlWriter, XmlWriterConfig};

use crate::call::{free, ignore};
use crate::ffi::{ExiPyMethodDef, ExiPyTypeDef};
use crate::value::{ExiPyVal, PyError, PyResult};

use super::ContentHandler;
use super::generator::{Generator, PyOutSink, Shared};
use super::host::{HostRef, get_stdout};

static DOC: &CStr = cr#"XMLGenerator(out=None, encoding='iso-8859-1', short_empty_elements=False)

SAX ContentHandler (and LexicalHandler) that writes XML events to a stream.
A binary stream gets bytes in encoding, which may be any that Python knows. A
text stream gets str, and encoding is only declared.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> g = exi.sax.XMLGenerator(buf, encoding='utf-8', short_empty_elements=True)
>>> g.startDocument()
>>> g.startElement('item', exi.sax.AttributesImpl({'id': '1'}))
>>> g.characters('hello')
>>> g.endElement('item')
>>> g.endDocument()
>>> buf.getvalue()
'<?xml version="1.0" encoding="utf-8"?>\n<item id="1">hello</item>'
>>> out = io.BytesIO()
>>> exi.sax.parseString('<a>\u00e9 \u20ac</a>', exi.sax.XMLGenerator(out))
>>> out.getvalue()
b'<?xml version="1.0" encoding="iso-8859-1"?>\n<a>\xe9 &#8364;</a>'
"#;

static START_DOC_DOC: &CStr = c"startDocument()

Write the XML declaration.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> g = exi.sax.XMLGenerator(buf, encoding='utf-8')
>>> g.startDocument()
>>> buf.getvalue().startswith('<?xml ')
True
";

static END_DOC_DOC: &CStr = c"endDocument()

Finish writing the XML document and flush output.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> g = exi.sax.XMLGenerator(buf)
>>> g.startElement('a', exi.sax.AttributesImpl({}))
>>> g.endElement('a')
>>> g.endDocument()
>>> buf.getvalue()
'<a/>'
";

static START_PREFIX_DOC: &CStr = cr#"startPrefixMapping(prefix, uri)

Begin a namespace prefix mapping for the next element.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> g = exi.sax.XMLGenerator(buf)
>>> g.startPrefixMapping('p', 'urn:p')
>>> g.startElementNS(('urn:p', 'a'), 'p:a', exi.sax.AttributesNSImpl({}, {}))
>>> g.endElementNS(('urn:p', 'a'), 'p:a')
>>> g.endPrefixMapping('p')
>>> g.endDocument()
>>> buf.getvalue()
'<p:a xmlns:p="urn:p"/>'
"#;

static END_PREFIX_DOC: &CStr = c"endPrefixMapping(prefix)

End a namespace prefix mapping.

>>> import io, exi.sax
>>> g = exi.sax.XMLGenerator(io.StringIO())
>>> g.startPrefixMapping('p', 'urn:p')
>>> g.endPrefixMapping('p')
";

static START_ELEM_DOC: &CStr = cr#"startElement(name, attrs)

Write the start tag of an element.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> g = exi.sax.XMLGenerator(buf)
>>> g.startElement('tag', exi.sax.AttributesImpl({'k': 'v'}))
>>> g.endElement('tag')
>>> g.endDocument()
>>> buf.getvalue()
'<tag k="v"/>'
"#;

static END_ELEM_DOC: &CStr = c"endElement(name)

Write the end tag of an element.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> g = exi.sax.XMLGenerator(buf)
>>> g.startElement('tag', exi.sax.AttributesImpl({}))
>>> g.endElement('tag')
>>> g.endDocument()
>>> buf.getvalue()
'<tag/>'
";

static START_ELEM_NS_DOC: &CStr = c"startElementNS(name, qname, attrs)

Write the start tag of a namespace-qualified element.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> g = exi.sax.XMLGenerator(buf)
>>> g.startElementNS((None, 'tag'), 'tag', exi.sax.AttributesNSImpl({}, {}))
>>> g.endElementNS((None, 'tag'), 'tag')
>>> g.endDocument()
>>> buf.getvalue()
'<tag/>'
";

static END_ELEM_NS_DOC: &CStr = c"endElementNS(name, qname)

Write the end tag of a namespace-qualified element.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> g = exi.sax.XMLGenerator(buf)
>>> g.startElementNS((None, 'tag'), 'tag', exi.sax.AttributesNSImpl({}, {}))
>>> g.endElementNS((None, 'tag'), 'tag')
>>> g.endDocument()
>>> buf.getvalue()
'<tag/>'
";

static CHARS_DOC: &CStr = c"characters(content)

Write escaped character data.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> g = exi.sax.XMLGenerator(buf)
>>> g.startElement('p', exi.sax.AttributesImpl({}))
>>> g.characters('a < b & c')
>>> g.endElement('p')
>>> g.endDocument()
>>> buf.getvalue()
'<p>a &lt; b &amp; c</p>'
";

static IGNORABLE_WS_DOC: &CStr = c"ignorableWhitespace(whitespace)

Write ignorable whitespace.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> g = exi.sax.XMLGenerator(buf)
>>> g.startElement('p', exi.sax.AttributesImpl({}))
>>> g.ignorableWhitespace('  ')
>>> g.endElement('p')
>>> g.endDocument()
>>> buf.getvalue()
'<p>  </p>'
";

static PI_DOC: &CStr = c"processingInstruction(target, data)

Write a processing instruction.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> g = exi.sax.XMLGenerator(buf)
>>> g.processingInstruction('pi', 'val')
>>> g.startElement('a', exi.sax.AttributesImpl({}))
>>> g.endElement('a')
>>> g.endDocument()
>>> buf.getvalue()
'<?pi val?><a/>'
";

static COMMENT_DOC: &CStr = c"comment(content)

Write an XML comment.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> g = exi.sax.XMLGenerator(buf)
>>> g.comment(' note ')
>>> g.startElement('a', exi.sax.AttributesImpl({}))
>>> g.endElement('a')
>>> g.endDocument()
>>> buf.getvalue()
'<!-- note --><a/>'
";

struct State {
    generator: Shared,
    encoding: String,
}

fn new([out, encoding, short_empty_elements]: &[ExiPyVal; 3]) -> PyResult {
    let out = match out.given() {
        Some(out) => HostRef::from_val(out).ok_or(PyError::type_error(
            c"XMLGenerator() expected a writable file-like object",
        ))?,
        None => get_stdout()?,
    };
    let encoding: String = encoding
        .opt_text(c"encoding must be a string")?
        .unwrap_or("iso-8859-1")
        .into();
    // Checked, then ignored: empty elements are always written short.
    short_empty_elements.flag(c"short_empty_elements must be a bool")?;
    let out = PyOutSink::encoded(out, &encoding)?;
    let config = XmlWriterConfig::new().prefixes(PrefixPolicy::FromEvents);
    let writer = XmlWriter::new(out.clone(), config);
    let generator = Shared::new(Generator::new(writer, out, None));
    Ok(ExiPyVal::object(State { generator, encoding }, &TYPE_DEF))
}

fn start_document(st: &State, _: &[ExiPyVal; 0]) -> PyResult<()> {
    let encoding = &st.encoding;
    let decl = format!("<?xml version=\"1.0\" encoding=\"{encoding}\"?>\n");
    st.generator.with(|g| {
        let written = g.out.write(decl.as_bytes());
        g.check(written)
    })
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "startDocument"(0) => start_document, START_DOC_DOC;
    "endDocument"(0) => |st: &State, _| {
        st.generator.with(|g| g.end_document())
    }, END_DOC_DOC;
    "startPrefixMapping"(2) => |st: &State, args| {
        st.generator.with(|g| g.start_prefix_mapping(args))
    }, START_PREFIX_DOC;
    "endPrefixMapping"(1) => ignore, END_PREFIX_DOC;
    "startElement"(2) => |st: &State, args| {
        st.generator.with(|g| g.start_element(args))
    }, START_ELEM_DOC;
    "endElement"(1) => |st: &State, _| {
        st.generator.with(|g| g.end_element())
    }, END_ELEM_DOC;
    "startElementNS"(3) => |st: &State, args| {
        st.generator.with(|g| g.start_element_ns(args))
    }, START_ELEM_NS_DOC;
    "endElementNS"(2) => |st: &State, _| {
        st.generator.with(|g| g.end_element())
    }, END_ELEM_NS_DOC;
    "characters"(1) => |st: &State, args| {
        st.generator.with(|g| g.characters(args))
    }, CHARS_DOC;
    "ignorableWhitespace"(1) => |st: &State, args| {
        st.generator.with(|g| g.characters(args))
    }, IGNORABLE_WS_DOC;
    "processingInstruction"(2) => |st: &State, args| {
        st.generator.with(|g| g.processing_instruction(args))
    }, PI_DOC;
    "comment"(1) => |st: &State, args| {
        st.generator.with(|g| g.comment(args))
    }, COMMENT_DOC;
};

/// Type descriptor for `exi.sax.XMLGenerator`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(
        "XMLGenerator"["out", "encoding", "short_empty_elements"] => new
    ),
    new_kw_names: keywords!("out", "encoding", "short_empty_elements"),
    free_fn: Some(free::<State>),
    methods: METHODS.as_ptr(),
    base_type: &ContentHandler::TYPE_DEF,
    ..ExiPyTypeDef::new(c"XMLGenerator", c"exi.sax.XMLGenerator", DOC)
};
