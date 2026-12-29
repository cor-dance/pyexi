use alloc::vec::Vec;
use core::ffi::{CStr, c_char};

use exi::dom::{Document as ExiDocument, DocumentBuilder};
use exi::grammar::Grammars;
use exi::strings::GlobalStrings;
use exi::xml::{XmlConfig, XmlReader};
use exi::{
    EventSource, Options, Preserve, Reader, ReaderConfig, Writer, WriterConfig,
};

use crate::codec::{is_exi, load_grammar_set, pump, read_one, schema_arg};
use crate::ffi::{
    ExiPyConstDef, ExiPyMethodDef, ExiPyModuleDef, ExiPyTypePtr,
};
use crate::sax::host::{HostRef, as_bytes_val, call_method};
use crate::value::{ExiPyVal, PyError, PyResult};

/// One file per Python class, named as it is.
macro_rules! classes {
    ($($name:ident)+) => {
        $(#[allow(non_snake_case)]
        pub mod $name;)+
    };
}

classes! {
    Attr Comment DOMException DOMImplementation Document DocumentFragment DocumentStream DocumentType Element NamedNodeMap Node NodeList ProcessingInstruction Text
}
mod children;
pub mod inner;
mod serialize;

use inner::{DomDocInner, DomNodeHandle};

static DOM_DOC: &CStr =
    cr#"Layer 2 document tree interface (DOM) for XML and EXI.

Mirrors Python's ``xml.dom`` / ``xml.dom.minidom`` API on top of libexi.

>>> import exi.dom
>>> doc = exi.dom.parseString('<catalog><book id="1">EXI</book></catalog>')
>>> doc.documentElement.tagName
'catalog'
>>> doc.getElementsByTagName('book')[0].getAttribute('id')
'1'
"#;

static PARSE_DOC: &CStr =
    cr#"parse(file, parser=None, bufsize=None, schema=None, strict=False)

Parse an XML or EXI document from a filename or file-like object.

>>> import io, exi.dom
>>> doc = exi.dom.parse(io.BytesIO(b'<root><a/></root>'))
>>> doc.toxml()
'<root><a/></root>'

schema is XSD text or the bytes of an .exig file, and is what EXI input was
written with. strict takes only what is valid by it. parser and bufsize are
ignored.

>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...     <xs:element name="n" type="xs:int"/></xs:schema>'''
>>> packet = exi.dom.parseString('<n>7</n>').toexi(schema=xsd, strict=True)
>>> exi.dom.parse(io.BytesIO(packet), schema=xsd, strict=True).toxml()
'<n>7</n>'
"#;

static PARSE_STRING_DOC: &CStr = cr#"parseString(string, parser=None, schema=None, strict=False)

Parse an XML or EXI document from a str or bytes, optionally with an XSD/EXIG schema.

>>> import exi.dom
>>> doc = exi.dom.parseString('<msg>hello</msg>')
>>> doc.documentElement.firstChild.data
'hello'

schema and strict are as for parse():

>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...     <xs:element name="n" type="xs:int"/></xs:schema>'''
>>> exi.dom.parseString('<n>7</n>', schema=xsd, strict=True).toxml()
'<n>7</n>'
>>> try:
...     exi.dom.parseString('<n>seven</n>', schema=xsd, strict=True)
... except exi.dom.ValidationErr as e:
...     print(e)
Unencodable: not an integer
"#;

static GET_IMPL_DOC: &CStr = c"getDOMImplementation(name=None, features=())

Return a DOMImplementation object.

>>> import exi.dom
>>> impl = exi.dom.getDOMImplementation()
>>> impl.hasFeature('XML', '1.0')
True
";

pub(crate) fn read_exi(
    strings: &'static GlobalStrings,
    grammars: &Grammars<'_>,
    bytes: &[u8],
) -> exi::Result<ExiDocument<'static>> {
    let mut r: Reader = Reader::new(ReaderConfig::new(grammars))?;
    let mut tree = DocumentBuilder::new(strings);
    read_one(&mut r, bytes, &mut tree)?;
    tree.finish()
}

/// True for text that names an encoding other than UTF-8. That is what
/// its bytes had before they were decoded.
fn declares_an_encoding(text: &[u8]) -> bool {
    let text = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text);
    let Some(rest) = text.strip_prefix(b"<?xml") else { return false };
    let end = rest.iter().position(|&b| b == b'>').unwrap_or(rest.len());
    let declaration = rest[..end].to_ascii_lowercase();
    let has =
        |name: &[u8]| declaration.windows(name.len()).any(|part| part == name);
    has(b"encoding") && !has(b"utf-8")
}

/// True for XML that declares `version="1.1"`, in any encoding. It has
/// been parsed, so the declaration is well-formed.
fn declares_xml11(xml: &[u8]) -> bool {
    // UTF-16 has a zero in every other byte here.
    let ascii = |b: &u8| b.is_ascii() && *b != 0;
    let head: Vec<u8> =
        xml.iter().take(400).copied().filter(|b| ascii(b)).collect();
    head.starts_with(b"<?xml")
        && head.split(|b| matches!(b, b'"' | b'\'')).nth(1) == Some(b"1.1")
}

/// A document from text, whatever encoding it names.
fn read_text(
    strings: &'static GlobalStrings,
    text: &[u8],
) -> exi::Result<ExiDocument<'static>> {
    let set = load_grammar_set(None)?;
    let grammars = set.attach(strings)?;
    let config =
        XmlConfig::new().report_doctype(true).ignore_declared_encoding(true);
    let mut r: XmlReader = XmlReader::new(config, &grammars);
    let mut tree = DocumentBuilder::new(strings);
    pump(&mut r, text, XmlReader::feed, XmlReader::end_input, |r| {
        r.drain(&mut tree)
    })?;
    tree.finish()
}

/// Encodes XML text with a schema, so that its values get their types.
/// `strict` leaves out what a schema never describes: comments,
/// processing instructions and prefixes.
fn encode(
    grammars: &Grammars<'_>,
    xml: &[u8],
    is_text: bool,
    strict: bool,
) -> exi::Result<Vec<u8>> {
    let config = XmlConfig::new()
        .report_doctype(!strict)
        .ignore_declared_encoding(is_text);
    let mut r: XmlReader = XmlReader::new(config, grammars);
    let keep = match strict {
        true => Preserve::empty(),
        false => !Preserve::LEXICAL_VALUES,
    };
    let options = Options::builder().strict(strict).preserve(keep).build()?;
    let config = WriterConfig::new(options, grammars);
    let mut w = Writer::new(Vec::new(), config)?;
    pump(&mut r, xml, XmlReader::feed, XmlReader::end_input, |r| {
        r.drain(&mut w)
    })?;
    Ok(w.into_sink())
}

/// Parses EXI or XML. `schema` and `strict` are arguments.
fn parse_value(
    source: &ExiPyVal,
    schema: &ExiPyVal,
    strict: &ExiPyVal,
) -> PyResult {
    let schema = schema_arg(schema)?;
    let strict = strict.flag(STRICT)?;
    Ok(document(source, schema, strict)?.into_object())
}

/// A document from EXI or XML, as `str` or `bytes`.
pub(crate) fn document(
    source: &ExiPyVal,
    schema: Option<&[u8]>,
    strict: bool,
) -> exi::Result<DomNodeHandle> {
    let bytes = source.as_bytes().unwrap_or(&[]);
    let is_text = source.is_text();
    let is_exi = is_exi(bytes);
    let document = DomDocInner::build(|strings| {
        if !is_exi && schema.is_none() {
            if is_text && declares_an_encoding(bytes) {
                return read_text(strings, bytes);
            }
            return ExiDocument::parse_xml(strings, bytes);
        }
        let set = load_grammar_set(schema)?;
        let grammars = set.attach(strings)?;
        if is_exi {
            return read_exi(strings, &grammars, bytes);
        }
        let exi = encode(&grammars, bytes, is_text, strict)?;
        read_exi(strings, &grammars, &exi)
    })?;
    document.doc.borrow_mut().xml11 = !is_exi && declares_xml11(bytes);
    Ok(document)
}

const STRICT: &CStr = c"strict must be bool";

fn parse_string(
    (): (),
    [string, _parser, schema, strict]: &[ExiPyVal; 4],
) -> PyResult {
    let Some(string) = string.set() else {
        return Err(PyError::type_error(
            c"parseString() missing required argument: 'string'",
        ));
    };
    if string.as_bytes().is_none() {
        let msg = c"parseString() expected str or bytes";
        return Err(PyError::type_error(msg));
    }
    parse_value(string, schema, strict)
}

fn parse(
    (): (),
    [file, _parser, _bufsize, schema, strict]: &[ExiPyVal; 5],
) -> PyResult {
    let Some(file) = file.set() else {
        return Err(PyError::type_error(
            c"parse() missing required argument: 'file'",
        ));
    };
    // Before the file is read.
    strict.flag(STRICT)?;
    if let Some(path) = file.as_utf8() {
        let bytes = std::fs::read(path)
            .map_err(|_| PyError::runtime(c"failed to read file"))?;
        return parse_value(&ExiPyVal::borrowed_bytes(&bytes), schema, strict);
    }
    let Some(stream) = HostRef::from_val(file) else {
        return Err(PyError::type_error(
            c"parse() expected filename or file-like object",
        ));
    };
    let data = HostRef::from_val(&call_method(&stream, c"read", &[])?);
    let Some(val) = data.as_ref().and_then(as_bytes_val) else {
        let msg = c"file.read() must return str or bytes";
        return Err(PyError::type_error(msg));
    };
    parse_value(&val, schema, strict)
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "parse"["file", "parser", "bufsize", "schema", "strict"] => parse, PARSE_DOC;
    "parseString"["string", "parser", "schema", "strict"] => parse_string,
        PARSE_STRING_DOC;
    "getDOMImplementation"["name", "features"] => |(), _| {
        DOMImplementation::implementation()
    }, GET_IMPL_DOC;
};

/// A base class comes before its subclasses.
static TYPES: &[ExiPyTypePtr] = &[
    ExiPyTypePtr(&DOMException::TYPE_DEF),
    ExiPyTypePtr(&DOMException::IndexSizeErr::TYPE_DEF),
    ExiPyTypePtr(&DOMException::HierarchyRequestErr::TYPE_DEF),
    ExiPyTypePtr(&DOMException::WrongDocumentErr::TYPE_DEF),
    ExiPyTypePtr(&DOMException::InvalidCharacterErr::TYPE_DEF),
    ExiPyTypePtr(&DOMException::NotFoundErr::TYPE_DEF),
    ExiPyTypePtr(&DOMException::NotSupportedErr::TYPE_DEF),
    ExiPyTypePtr(&DOMException::InuseAttributeErr::TYPE_DEF),
    ExiPyTypePtr(&DOMException::InvalidStateErr::TYPE_DEF),
    ExiPyTypePtr(&DOMException::SyntaxErr::TYPE_DEF),
    ExiPyTypePtr(&DOMException::NamespaceErr::TYPE_DEF),
    ExiPyTypePtr(&DOMException::ValidationErr::TYPE_DEF),
    ExiPyTypePtr(&DOMImplementation::TYPE_DEF),
    ExiPyTypePtr(&NodeList::TYPE_DEF),
    ExiPyTypePtr(&NamedNodeMap::TYPE_DEF),
    ExiPyTypePtr(&Node::TYPE_DEF),
    ExiPyTypePtr(&Document::TYPE_DEF),
    ExiPyTypePtr(&Element::TYPE_DEF),
    ExiPyTypePtr(&Attr::TYPE_DEF),
    ExiPyTypePtr(&Text::TYPE_DEF),
    ExiPyTypePtr(&Comment::TYPE_DEF),
    ExiPyTypePtr(&ProcessingInstruction::TYPE_DEF),
    ExiPyTypePtr(&DocumentType::TYPE_DEF),
    ExiPyTypePtr(&DocumentFragment::TYPE_DEF),
    ExiPyTypePtr(&DocumentStream::TYPE_DEF),
    ExiPyTypePtr::NULL,
];

/// Integer constants of `$module` under their own names.
macro_rules! constants {
    ($($module:ident: $($name:ident)+;)+) => {
        &[
            $($(ExiPyConstDef::new(
                crate::call::cstr(concat!(stringify!($name), "\0")),
                ExiPyVal::int($module::$name),
            ),)+)+
            ExiPyConstDef::SENTINEL,
        ]
    };
}

static CONSTANTS: &[ExiPyConstDef] = constants! {
    Node:
        ELEMENT_NODE ATTRIBUTE_NODE TEXT_NODE CDATA_SECTION_NODE
        ENTITY_REFERENCE_NODE ENTITY_NODE PROCESSING_INSTRUCTION_NODE
        COMMENT_NODE DOCUMENT_NODE DOCUMENT_TYPE_NODE
        DOCUMENT_FRAGMENT_NODE NOTATION_NODE;
    DOMException:
        INDEX_SIZE_ERR HIERARCHY_REQUEST_ERR WRONG_DOCUMENT_ERR
        INVALID_CHARACTER_ERR NOT_FOUND_ERR NOT_SUPPORTED_ERR
        INUSE_ATTRIBUTE_ERR INVALID_STATE_ERR SYNTAX_ERR NAMESPACE_ERR
        VALIDATION_ERR;
};

/// Descriptor for the `exi.dom` submodule.
pub static MODULE: ExiPyModuleDef = ExiPyModuleDef {
    methods: METHODS.as_ptr(),
    types: TYPES.as_ptr(),
    constants: CONSTANTS.as_ptr(),
    ..ExiPyModuleDef::new(c"dom", c"exi.dom", DOM_DOC)
};

/// Returns a null-terminated pointer to the static exi.dom module
/// docstring.
#[unsafe(no_mangle)]
pub extern "C" fn exi_py_dom_doc() -> *const c_char {
    DOM_DOC.as_ptr()
}
