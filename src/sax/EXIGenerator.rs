use alloc::boxed::Box;
use core::ffi::CStr;

use exi::exi2::{DocumentConfig, StreamWriter};
use exi::{ErrorKind, Event, EventSink, Options, Writer, WriterConfig};

use crate::call::{free, ignore};
use crate::codec::{OwnGrammars, options_args, schema_arg};
use crate::exi2::load_grammar_file;
use crate::ffi::{ExiPyMethodDef, ExiPyTypeDef};
use crate::value::{ExiPyVal, PyError, PyResult};

use super::ContentHandler;
use super::SAXException;
use super::generator::{Generator, PyOutSink, Shared};
use super::host::HostRef;
use super::version::Version;

static DOC: &CStr = cr#"EXIGenerator(out, schema=None, strict=False, coding='bit-packed', preserve=(), version='exi1')

SAX ContentHandler (and LexicalHandler) that writes EXI to a binary file.

>>> import io, exi.dom, exi.sax
>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out)
>>> g.startDocument()
>>> g.startElement('item', {'id': '1'})
>>> g.characters('hello')
>>> g.endElement('item')
>>> g.endDocument()
>>> exi.dom.parseString(out.getvalue()).toxml()
'<item id="1">hello</item>'

schema, strict, coding and preserve are those of exi.dom.Document.toexi():

>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...     <xs:element name="n" type="xs:int"/></xs:schema>'''
>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out, schema=xsd, strict=True,
...                          coding='byte-aligned')
>>> exi.sax.parseString('<n>7</n>', g)
>>> exi.dom.parseString(out.getvalue(), schema=xsd).toxml()
'<n>7</n>'

Without 'comments' and 'pis' in preserve, comment() and
processingInstruction() write nothing:

>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out, preserve=['pis'])
>>> exi.sax.parseString('<a><?go now?></a>', g)
>>> exi.dom.parseString(out.getvalue()).toxml()
'<a><?go now?></a>'

version='exi2' writes EXI 2, whose format is still a draft. It will be the default
one day. One generator then writes any number of documents to the stream, one
after another, and schema goes into the stream ahead of them:

>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out, schema=xsd, version='exi2')
>>> for text in '<n>7</n>', '<n>8</n>':
...     exi.sax.parseString(text, g)
>>> exi.sax.parseString(out.getvalue(), exi.sax.ContentHandler(), version='exi2')

endDocument() writes the whole document, because its length comes first. After
an error the generator cannot be used, and the document is left out.
exi.exi2.StreamWriter.generator() has more options.

A prefix in a name must be declared, by startPrefixMapping() or an xmlns
attribute. Any other is a SAXException, because EXI writes the URI.
"#;

fn new(
    [out, schema, strict, coding, preserve, version]: &[ExiPyVal; 6],
) -> PyResult {
    let msg = c"EXIGenerator() expected a writable binary file";
    let out = out.given().and_then(HostRef::from_val);
    let out = PyOutSink::new(out.ok_or(PyError::type_error(msg))?);
    if out.is_text() {
        return Err(PyError::type_error(msg));
    }
    let error = |e: exi::Error| SAXException::error(&e);
    let options = options_args([strict, coding, preserve])?;
    if Version::exi_arg(version)? == Version::Exi2 {
        let stream = Stream::new(out.clone(), schema_arg(schema)?, options);
        let stream = stream
            .map_err(|e| out.take_raised().unwrap_or_else(|| error(e)))?;
        let generator = Generator::new(stream, out, None);
        return Ok(ExiPyVal::object(Shared::new(generator), &TYPE_DEF));
    }
    let grammars = OwnGrammars::new(schema_arg(schema)?).map_err(error)?;
    // SAFETY: `Generator` drops the writer before `grammars`.
    let config = WriterConfig::new(options, unsafe { grammars.get() });
    let writer = Writer::new(out.clone(), config).map_err(error)?;
    let keep = Some(Box::new(grammars) as _);
    let generator = Generator::new(writer, out, keep);
    Ok(ExiPyVal::object(Shared::new(generator), &TYPE_DEF))
}

/// Writes documents one after another to an EXI 2 stream. The first
/// event of each starts it.
struct Stream {
    writer: StreamWriter<PyOutSink>,
    config: DocumentConfig,
    is_open: bool,
    failed: bool,
}

impl Stream {
    fn new(
        out: PyOutSink,
        schema: Option<&[u8]>,
        options: Options,
    ) -> exi::Result<Self> {
        let file = schema.map(load_grammar_file).transpose()?;
        let mut writer = StreamWriter::new(out)?;
        let mut config = DocumentConfig::new(options);
        if let Some(file) = file {
            config = config.grammar(writer.grammar(&file)?);
        }
        Ok(Self { writer, config, is_open: false, failed: false })
    }

    fn write(&mut self, event: &Event<'_>) -> exi::Result<()> {
        if !self.is_open {
            self.writer.start_document(self.config.clone())?;
            self.is_open = true;
        }
        self.writer.event(event)?;
        self.is_open = !matches!(event, Event::EndDocument);
        Ok(())
    }
}

impl EventSink for Stream {
    fn event(&mut self, event: &Event<'_>) -> exi::Result<()> {
        if self.failed {
            let msg = "the generator stopped at an error";
            return Err(exi::Error::new(ErrorKind::State, msg));
        }
        let written = self.write(event);
        self.failed = written.is_err();
        written
    }
}

static START_DOCUMENT_DOC: &CStr = c"startDocument()

Do nothing: the first element writes the EXI header.

>>> import io, exi.dom, exi.sax
>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out)
>>> g.startDocument()
>>> out.getvalue()
b''
>>> g.startElement('a', {})
>>> g.endElement('a')
>>> g.endDocument()
>>> exi.dom.parseString(out.getvalue()).toxml()
'<a/>'
";

static END_DOCUMENT_DOC: &CStr = c"endDocument()

Finish the document and write what is left.

>>> import io, exi.dom, exi.sax
>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out)
>>> g.startElement('a', {})
>>> g.endElement('a')
>>> g.endDocument()
>>> exi.dom.parseString(out.getvalue()).toxml()
'<a/>'
";

static START_PREFIX_MAPPING_DOC: &CStr = cr#"startPrefixMapping(prefix, uri)

Declare a prefix for the next element.

>>> import io, exi.dom, exi.sax
>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out, preserve=['prefixes'])
>>> g.startPrefixMapping('p', 'urn:p')
>>> g.startElementNS(('urn:p', 'a'), 'p:a', {})
>>> g.endElementNS(('urn:p', 'a'), 'p:a')
>>> g.endPrefixMapping('p')
>>> g.endDocument()
>>> exi.dom.parseString(out.getvalue()).toxml()
'<p:a xmlns:p="urn:p"/>'
"#;

static END_PREFIX_MAPPING_DOC: &CStr = cr#"endPrefixMapping(prefix)

Do nothing: a declaration ends with its element.

>>> import io, exi.dom, exi.sax
>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out, preserve=['prefixes'])
>>> g.startPrefixMapping('p', 'urn:p')
>>> g.startElementNS(('urn:p', 'a'), 'p:a', {})
>>> g.endElementNS(('urn:p', 'a'), 'p:a')
>>> g.endPrefixMapping('p')
>>> g.endDocument()
>>> exi.dom.parseString(out.getvalue()).toxml()
'<p:a xmlns:p="urn:p"/>'
"#;

static START_ELEMENT_DOC: &CStr = cr#"startElement(name, attrs)

Write the start of an element.

>>> import io, exi.dom, exi.sax
>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out)
>>> g.startElement('a', {'x': '1'})
>>> g.endElement('a')
>>> g.endDocument()
>>> exi.dom.parseString(out.getvalue()).toxml()
'<a x="1"/>'
"#;

static END_ELEMENT_DOC: &CStr = c"endElement(name)

Write the end of an element.

>>> import io, exi.dom, exi.sax
>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out)
>>> g.startElement('a', {})
>>> g.startElement('b', {})
>>> g.endElement('b')
>>> g.startElement('c', {})
>>> g.endElement('c')
>>> g.endElement('a')
>>> g.endDocument()
>>> exi.dom.parseString(out.getvalue()).toxml()
'<a><b/><c/></a>'
";

static START_ELEMENT_NS_DOC: &CStr = cr#"startElementNS(name, qname, attrs)

Write the start of an element, with name as (uri, localname).

>>> import io, exi.dom, exi.sax
>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out)
>>> g.startElementNS(('urn:p', 'a'), None, {(None, 'x'): '1'})
>>> g.endElementNS(('urn:p', 'a'), None)
>>> g.endDocument()
>>> exi.dom.parseString(out.getvalue()).toxml()
'<a xmlns="urn:p" x="1"/>'
"#;

static END_ELEMENT_NS_DOC: &CStr = cr#"endElementNS(name, qname)

Write the end of an element.

>>> import io, exi.dom, exi.sax
>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out)
>>> g.startElementNS(('urn:p', 'a'), None, {})
>>> g.endElementNS(('urn:p', 'a'), None)
>>> g.endDocument()
>>> exi.dom.parseString(out.getvalue()).toxml()
'<a xmlns="urn:p"/>'
"#;

static CHARACTERS_DOC: &CStr = c"characters(content)

Write character data.

>>> import io, exi.dom, exi.sax
>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out)
>>> g.startElement('a', {})
>>> g.characters('1 < 2')
>>> g.endElement('a')
>>> g.endDocument()
>>> exi.dom.parseString(out.getvalue()).toxml()
'<a>1 &lt; 2</a>'
";

static IGNORABLE_WHITESPACE_DOC: &CStr = c"ignorableWhitespace(whitespace)

Write whitespace.

>>> import io, exi.dom, exi.sax
>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out)
>>> g.startElement('a', {})
>>> g.ignorableWhitespace('  ')
>>> g.endElement('a')
>>> g.endDocument()
>>> exi.dom.parseString(out.getvalue()).toxml()
'<a>  </a>'
";

static PROCESSING_INSTRUCTION_DOC: &CStr = c"processingInstruction(target, data)

Write a processing instruction, if preserve has 'pis'.

>>> import io, exi.dom, exi.sax
>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out, preserve=['pis'])
>>> g.startElement('a', {})
>>> g.processingInstruction('go', 'now')
>>> g.endElement('a')
>>> g.endDocument()
>>> exi.dom.parseString(out.getvalue()).toxml()
'<a><?go now?></a>'
";

static COMMENT_DOC: &CStr = c"comment(content)

Write a comment, if preserve has 'comments'.

>>> import io, exi.dom, exi.sax
>>> out = io.BytesIO()
>>> g = exi.sax.EXIGenerator(out, preserve=['comments'])
>>> g.startElement('a', {})
>>> g.comment('note')
>>> g.endElement('a')
>>> g.endDocument()
>>> exi.dom.parseString(out.getvalue()).toxml()
'<a><!--note--></a>'
";

static METHODS: &[ExiPyMethodDef] = methods! {
    "startDocument"(0) => ignore,
        START_DOCUMENT_DOC;
    "endDocument"(0) => |g: &Shared, _| g.with(|g| g.end_document()),
        END_DOCUMENT_DOC;
    "startPrefixMapping"(2) => |g: &Shared, a| g.with(|g| g.start_prefix_mapping(a)),
        START_PREFIX_MAPPING_DOC;
    "endPrefixMapping"(1) => ignore,
        END_PREFIX_MAPPING_DOC;
    "startElement"(2) => |g: &Shared, a| g.with(|g| g.start_element(a)),
        START_ELEMENT_DOC;
    "endElement"(1) => |g: &Shared, _| g.with(|g| g.end_element()),
        END_ELEMENT_DOC;
    "startElementNS"(3) => |g: &Shared, a| g.with(|g| g.start_element_ns(a)),
        START_ELEMENT_NS_DOC;
    "endElementNS"(2) => |g: &Shared, _| g.with(|g| g.end_element()),
        END_ELEMENT_NS_DOC;
    "characters"(1) => |g: &Shared, a| g.with(|g| g.characters(a)),
        CHARACTERS_DOC;
    "ignorableWhitespace"(1) => |g: &Shared, a| g.with(|g| g.characters(a)),
        IGNORABLE_WHITESPACE_DOC;
    "processingInstruction"(2) => |g: &Shared, a| g.with(|g| g.processing_instruction(a)),
        PROCESSING_INSTRUCTION_DOC;
    "comment"(1) => |g: &Shared, a| g.with(|g| g.comment(a)),
        COMMENT_DOC;
};

/// Type descriptor for `exi.sax.EXIGenerator`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(
        "EXIGenerator"["out", "schema", "strict", "coding", "preserve", "version"] => new
    ),
    new_kw_names: keywords!("out", "schema", "strict", "coding", "preserve", "version"),
    free_fn: Some(free::<Shared>),
    methods: METHODS.as_ptr(),
    base_type: &ContentHandler::TYPE_DEF,
    ..ExiPyTypeDef::new(c"EXIGenerator", c"exi.sax.EXIGenerator", DOC)
};
