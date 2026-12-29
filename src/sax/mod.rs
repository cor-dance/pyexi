use alloc::vec::Vec;
use core::ffi::{CStr, c_char};

use crate::codec::schema_arg;
use crate::ffi::{
    ExiPyConstDef, ExiPyMethodDef, ExiPyModuleDef, ExiPyTypePtr,
};
use crate::value::{ExiPyVal, PyError, PyResult};

/// One file per Python class, named as it is.
macro_rules! classes {
    ($($name:ident)+) => {
        $(#[allow(non_snake_case)]
        pub mod $name;)+
    };
}

classes! {
    AttributesImpl AttributesNSImpl ContentHandler DTDHandler EXIGenerator EntityResolver ErrorHandler IncrementalParser InputSource LexicalHandler Locator SAXException SAXNotRecognizedException SAXNotSupportedException SAXParseException SAXReaderNotAvailable XMLFilterBase XMLGenerator XMLReader
}
mod engine;
mod escape;
pub mod generator;
pub mod host;
mod scope;
mod tag;

use InputSource::InputSourceState;
use XMLReader::{Setting, XMLReaderState};
use host::HostRef;

static SAX_DOC: &CStr =
    cr#"Layer 1 streaming event interface (SAX) for XML and EXI.

Mirrors Python's standard library ``xml.sax`` API on top of libexi.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> gen = exi.sax.XMLGenerator(buf)
>>> exi.sax.parseString('<a x="1">hi</a>', gen)
>>> buf.getvalue()
'<?xml version="1.0" encoding="iso-8859-1"?>\n<a x="1">hi</a>'

The same functions read EXI, and an EXIGenerator writes it:

>>> packet = io.BytesIO()
>>> exi.sax.parseString('<a x="1">hi</a>', exi.sax.EXIGenerator(packet))
>>> buf = io.StringIO()
>>> exi.sax.parseString(packet.getvalue(), exi.sax.XMLGenerator(buf, 'utf-8'))
>>> buf.getvalue()
'<?xml version="1.0" encoding="utf-8"?>\n<a x="1">hi</a>'
"#;

static MAKE_PARSER_DOC: &CStr = c"make_parser(parser_list=())

Create and return a new SAX XMLReader parser.

>>> import exi.sax
>>> p = exi.sax.make_parser()
>>> isinstance(p, exi.sax.XMLReader)
True
";

static PARSE_DOC: &CStr = cr#"parse(source, handler, errorHandler=None, schema=None)

Parse an XML or EXI document from a filename, InputSource, or file-like
object. schema is what EXI input was written with: XSD text, or the bytes of
an .exig file.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> exi.sax.parse(io.BytesIO(b'<root><child/></root>'), exi.sax.XMLGenerator(buf))
>>> buf.getvalue()
'<?xml version="1.0" encoding="iso-8859-1"?>\n<root><child/></root>'

Errors go to errorHandler, or are raised without one:

>>> class Errors(exi.sax.ErrorHandler):
...     def fatalError(self, exception):
...         print('line', exception.getLineNumber())
>>> exi.sax.parse(io.BytesIO(b'<a>'), exi.sax.ContentHandler(), Errors())
line 1

>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...     <xs:element name="n" type="xs:int"/></xs:schema>'''
>>> packet = io.BytesIO()
>>> exi.sax.parseString('<n>7</n>', exi.sax.EXIGenerator(packet, schema=xsd))
>>> _ = packet.seek(0)
>>> buf = io.StringIO()
>>> exi.sax.parse(packet, exi.sax.XMLGenerator(buf, 'utf-8'), schema=xsd)
>>> buf.getvalue()
'<?xml version="1.0" encoding="utf-8"?>\n<n>7</n>'
"#;

static PARSE_STRING_DOC: &CStr =
    cr#"parseString(string, handler, errorHandler=None, schema=None)

Parse an XML or EXI document from a string or bytes object. errorHandler and
schema are as for parse().

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> exi.sax.parseString('<msg>ok</msg>', exi.sax.XMLGenerator(buf))
>>> buf.getvalue()
'<?xml version="1.0" encoding="iso-8859-1"?>\n<msg>ok</msg>'

>>> class Errors(exi.sax.ErrorHandler):
...     def fatalError(self, exception):
...         print('line', exception.getLineNumber())
>>> exi.sax.parseString('<a>', exi.sax.ContentHandler(), Errors())
line 1

>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...     <xs:element name="n" type="xs:int"/></xs:schema>'''
>>> packet = io.BytesIO()
>>> exi.sax.parseString('<n>7</n>', exi.sax.EXIGenerator(packet, schema=xsd))
>>> buf = io.StringIO()
>>> exi.sax.parseString(packet.getvalue(), exi.sax.XMLGenerator(buf, 'utf-8'),
...                     schema=xsd)
>>> buf.getvalue()
'<?xml version="1.0" encoding="utf-8"?>\n<n>7</n>'
"#;

static ESCAPE_DOC: &CStr = cr#"escape(data, entities={})

Escape '&', '<', and '>' in a string of data.

>>> import exi.sax
>>> exi.sax.escape('a < b & c > d')
'a &lt; b &amp; c &gt; d'

entities is a dict of more to replace, and what with:

>>> exi.sax.escape('a < \xa9', {'\xa9': '&copy;'})
'a &lt; &copy;'
"#;

static UNESCAPE_DOC: &CStr = c"unescape(data, entities={})

Unescape '&amp;', '&lt;', and '&gt;' in a string of data.

>>> import exi.sax
>>> exi.sax.unescape('a &lt; b &amp; c &gt; d')
'a < b & c > d'

entities is a dict of more to replace, and what with:

>>> exi.sax.unescape('1 &lt; 2&nbsp;m', {'&nbsp;': ' '})
'1 < 2 m'
";

static QUOTEATTR_DOC: &CStr = cr#"quoteattr(data, entities={})

Escape and quote an attribute value.

>>> import exi.sax
>>> exi.sax.quoteattr('say "hi"')
'\'say "hi"\''

entities is a dict of more to replace, and what with:

>>> exi.sax.quoteattr('\xa9 2026', {'\xa9': '&copy;'})
'"&copy; 2026"'
"#;

static PREPARE_IS_DOC: &CStr = c"prepare_input_source(source, base='')

Turn a filename, file-like object, or InputSource into an InputSource.

>>> import exi.sax
>>> src = exi.sax.prepare_input_source('doc.xml')
>>> src.getSystemId()
'doc.xml'

base is ignored.
";

/// A reader that calls `handler`.
fn reader(
    handler: &ExiPyVal,
    errors: &ExiPyVal,
    schema: &ExiPyVal,
) -> PyResult<XMLReaderState> {
    Ok(XMLReaderState {
        content_handler: Setting::new(HostRef::from_val(handler)),
        error_handler: Setting::new(HostRef::from_val(errors)),
        schema: Setting::new(schema_arg(schema)?.map(Vec::from)),
        ..Default::default()
    })
}

fn parse(
    (): (),
    [source, handler, errors, schema]: &[ExiPyVal; 4],
) -> PyResult<()> {
    if source.set().is_none() || handler.set().is_none() {
        return Err(PyError::type_error(
            c"parse(source, handler) missing required arguments",
        ));
    }
    reader(handler, errors, schema)?.parse_source(source)
}

fn parse_string(
    (): (),
    [string, handler, errors, schema]: &[ExiPyVal; 4],
) -> PyResult<()> {
    if string.set().is_none() || handler.set().is_none() {
        return Err(PyError::type_error(
            c"parseString(string, handler) missing required arguments",
        ));
    }
    let Some(bytes) = string.as_bytes() else {
        let msg = c"parseString() expected str or bytes";
        return Err(PyError::type_error(msg));
    };
    reader(handler, errors, schema)?.finish(bytes, string.is_text())
}

fn prepare_input_source((): (), [source, _base]: &[ExiPyVal; 2]) -> PyResult {
    if source.has_handle(&InputSource::TYPE_DEF) {
        return Ok(*source);
    }
    let mut state = InputSourceState::default();
    if let Some(system_id) = source.as_utf8() {
        state.system_id = Some(system_id.into());
    } else {
        state.byte_stream = HostRef::from_val(source);
        if state.byte_stream.is_none() {
            return Err(PyError::type_error(
                c"expected InputSource, str, or file-like object",
            ));
        }
    }
    Ok(state.into_object())
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "make_parser"["parser_list"] => |(), _| {
        XMLReaderState::default().into_object()
    }, MAKE_PARSER_DOC;
    "parse"["source", "handler", "errorHandler", "schema"] => parse, PARSE_DOC;
    "parseString"["string", "handler", "errorHandler", "schema"] => parse_string,
        PARSE_STRING_DOC;
    "escape"["data", "entities"] => escape::escape, ESCAPE_DOC;
    "unescape"["data", "entities"] => escape::unescape, UNESCAPE_DOC;
    "quoteattr"["data", "entities"] => escape::quoteattr, QUOTEATTR_DOC;
    "prepare_input_source"["source", "base"] => prepare_input_source,
        PREPARE_IS_DOC;
};

/// A base class comes before its subclasses.
static TYPES: &[ExiPyTypePtr] = &[
    ExiPyTypePtr(&SAXException::TYPE_DEF),
    ExiPyTypePtr(&SAXParseException::TYPE_DEF),
    ExiPyTypePtr(&SAXNotRecognizedException::TYPE_DEF),
    ExiPyTypePtr(&SAXNotSupportedException::TYPE_DEF),
    ExiPyTypePtr(&SAXReaderNotAvailable::TYPE_DEF),
    ExiPyTypePtr(&ContentHandler::TYPE_DEF),
    ExiPyTypePtr(&ErrorHandler::TYPE_DEF),
    ExiPyTypePtr(&DTDHandler::TYPE_DEF),
    ExiPyTypePtr(&EntityResolver::TYPE_DEF),
    ExiPyTypePtr(&LexicalHandler::TYPE_DEF),
    ExiPyTypePtr(&Locator::TYPE_DEF),
    ExiPyTypePtr(&InputSource::TYPE_DEF),
    ExiPyTypePtr(&AttributesImpl::TYPE_DEF),
    ExiPyTypePtr(&AttributesNSImpl::TYPE_DEF),
    ExiPyTypePtr(&XMLReader::TYPE_DEF),
    ExiPyTypePtr(&IncrementalParser::TYPE_DEF),
    ExiPyTypePtr(&XMLFilterBase::TYPE_DEF),
    ExiPyTypePtr(&XMLGenerator::TYPE_DEF),
    ExiPyTypePtr(&EXIGenerator::TYPE_DEF),
    ExiPyTypePtr::NULL,
];

/// Features and properties under their names in `xml.sax.handler`.
macro_rules! constants {
    ($($name:literal => $value:ident;)+) => {
        &[
            $(ExiPyConstDef::new(
                $name,
                ExiPyVal::static_str(XMLReader::$value),
            ),)+
            ExiPyConstDef::SENTINEL,
        ]
    };
}

static CONSTANTS: &[ExiPyConstDef] = constants! {
    c"feature_namespaces" => FEATURE_NAMESPACES;
    c"feature_namespace_prefixes" => FEATURE_NAMESPACE_PREFIXES;
    c"feature_string_interning" => FEATURE_STRING_INTERNING;
    c"feature_validation" => FEATURE_VALIDATION;
    c"feature_external_ges" => FEATURE_EXTERNAL_GES;
    c"feature_external_pes" => FEATURE_EXTERNAL_PES;
    c"property_lexical_handler" => PROPERTY_LEXICAL_HANDLER;
    c"property_encoding" => PROPERTY_ENCODING;
    c"property_schema" => PROPERTY_SCHEMA;
};

/// Descriptor for the `exi.sax` submodule.
pub static MODULE: ExiPyModuleDef = ExiPyModuleDef {
    methods: METHODS.as_ptr(),
    types: TYPES.as_ptr(),
    constants: CONSTANTS.as_ptr(),
    ..ExiPyModuleDef::new(c"sax", c"exi.sax", SAX_DOC)
};

/// Returns a null-terminated pointer to the static exi.sax module
/// docstring.
#[unsafe(no_mangle)]
pub extern "C" fn exi_py_sax_doc() -> *const c_char {
    SAX_DOC.as_ptr()
}
