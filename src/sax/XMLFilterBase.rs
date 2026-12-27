use core::cell::Cell;
use core::ffi::{CStr, c_void};
use core::ptr;

use crate::call::free;
use crate::ffi::{ExiPyMethodDef, ExiPyTypeDef};
use crate::value::{ExiPyVal, PyError, PyResult};

use super::ErrorHandler::raise;
use super::XMLReader::{self, Setting, XMLReaderState};
use super::host::{HostRef, call_method, notify};

static DOC: &CStr = c"XMLFilterBase(parent=None)

Base class for SAX2 filters that sit between an XMLReader and client handlers.

>>> import io, exi.sax
>>> class UpperFilter(exi.sax.XMLFilterBase):
...     def characters(self, content):
...         super().characters(content.upper())
>>> parent = exi.sax.make_parser()
>>> flt = UpperFilter(parent)
>>> buf = io.StringIO()
>>> flt.setContentHandler(exi.sax.XMLGenerator(buf))
>>> flt.parse(io.StringIO('<a>hello</a>'))
>>> 'HELLO' in buf.getvalue()
True

Without a parent here, set one before parse():

>>> flt = exi.sax.XMLFilterBase()
>>> flt.getParent() is None
True
>>> flt.setParent(parent)
>>> exi.sax.XMLFilterBase(parent=flt).getParent() is flt
True
";

static GET_PARENT_DOC: &CStr = c"getParent()

Return the parent XMLReader, or None if not set.

>>> import exi.sax
>>> exi.sax.XMLFilterBase().getParent() is None
True
";

static SET_PARENT_DOC: &CStr = c"setParent(parent)

Set the parent XMLReader.

>>> import exi.sax
>>> f = exi.sax.XMLFilterBase()
>>> p = exi.sax.make_parser()
>>> f.setParent(p)
>>> f.getParent() is p
True
";

static PARSE_DOC: &CStr = cr#"parse(source)

Parse a document through the parent XMLReader.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> f = exi.sax.XMLFilterBase(exi.sax.make_parser())
>>> f.setContentHandler(exi.sax.XMLGenerator(buf, 'utf-8'))
>>> f.parse(io.StringIO('<a/>'))
>>> buf.getvalue()
'<?xml version="1.0" encoding="utf-8"?>\n<a/>'
"#;

/// `reader` is first: the methods of `XMLReader` read this as theirs.
#[repr(C)]
struct FilterRepr {
    reader: XMLReaderState,
    parent: Setting<Option<HostRef>>,
    /// The Python object, borrowed: it owns this state.
    self_ptr: Cell<*mut c_void>,
}

fn new([parent]: &[ExiPyVal; 1]) -> ExiPyVal {
    let filter = FilterRepr {
        reader: XMLReaderState::default(),
        parent: Setting::new(HostRef::from_val(parent)),
        self_ptr: Cell::new(ptr::null_mut()),
    };
    ExiPyVal::object(filter, &TYPE_DEF)
}

fn parse(filter: &FilterRepr, [source]: &[ExiPyVal; 1]) -> PyResult<()> {
    let Some(parent) = &filter.parent.get() else {
        let msg = c"XMLFilterBase has no parent XMLReader";
        return Err(PyError::runtime(msg));
    };
    if !filter.self_ptr.get().is_null() {
        let this = ExiPyVal::pyobj(filter.self_ptr.get(), false);
        for method in [
            c"setContentHandler",
            c"setErrorHandler",
            c"setDTDHandler",
            c"setEntityResolver",
        ] {
            notify(parent, method, &[this])?;
        }
    }
    notify(parent, c"parse", &[*source])
}

/// Passes an event on to the content handler.
fn forward<const N: usize>(
    filter: &FilterRepr,
    method: &CStr,
    args: &[ExiPyVal; N],
) -> PyResult<()> {
    match filter.reader.content_handler.get() {
        Some(handler) => notify(&handler, method, args),
        None => Ok(()),
    }
}

/// Passes a report on to the error handler, or does what
/// `ErrorHandler` does.
fn report(
    filter: &FilterRepr,
    method: &CStr,
    args: &[ExiPyVal; 1],
) -> PyResult<()> {
    match filter.reader.error_handler.get() {
        Some(handler) => notify(&handler, method, args),
        None if method == c"warning" => Ok(()),
        None => raise((), args),
    }
}

/// Passes a declaration on to the DTD handler.
fn declare<const N: usize>(
    filter: &FilterRepr,
    method: &CStr,
    args: &[ExiPyVal; N],
) -> PyResult<()> {
    match filter.reader.dtd_handler.get() {
        Some(handler) => notify(&handler, method, args),
        None => Ok(()),
    }
}

fn resolve_entity(filter: &FilterRepr, args: &[ExiPyVal; 2]) -> PyResult {
    match filter.reader.entity_resolver.get() {
        Some(resolver) => call_method(&resolver, c"resolveEntity", args),
        None => Ok(args[1]),
    }
}

const COUNT: &CStr = c"wrong argument count";

static SET_DOCUMENT_LOCATOR_DOC: &CStr = c"setDocumentLocator(locator)

Pass the event on to the content handler.

>>> import exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def setDocumentLocator(self, locator):
...         print(locator.getLineNumber())
>>> f = exi.sax.XMLFilterBase()
>>> f.setContentHandler(Handler())
>>> f.setDocumentLocator(exi.sax.Locator())
-1
";

static START_DOCUMENT_DOC: &CStr = c"startDocument()

Pass the event on to the content handler.

>>> import exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def startDocument(self):
...         print('start')
>>> f = exi.sax.XMLFilterBase()
>>> f.setContentHandler(Handler())
>>> f.startDocument()
start
";

static END_DOCUMENT_DOC: &CStr = c"endDocument()

Pass the event on to the content handler.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> f = exi.sax.XMLFilterBase()
>>> f.setContentHandler(exi.sax.XMLGenerator(buf, 'utf-8'))
>>> f.startElement('a', {})
>>> f.endElement('a')
>>> f.endDocument()
>>> buf.getvalue()
'<a/>'
";

static START_PREFIX_MAPPING_DOC: &CStr = cr#"startPrefixMapping(prefix, uri)

Pass the event on to the content handler.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> f = exi.sax.XMLFilterBase()
>>> f.setContentHandler(exi.sax.XMLGenerator(buf, 'utf-8'))
>>> f.startPrefixMapping('p', 'urn:p')
>>> f.startElementNS(('urn:p', 'a'), 'p:a', {})
>>> f.endElementNS(('urn:p', 'a'), 'p:a')
>>> f.endPrefixMapping('p')
>>> f.endDocument()
>>> buf.getvalue()
'<p:a xmlns:p="urn:p"/>'
"#;

static END_PREFIX_MAPPING_DOC: &CStr = c"endPrefixMapping(prefix)

Pass the event on to the content handler.

>>> import exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def endPrefixMapping(self, prefix):
...         print(prefix)
>>> f = exi.sax.XMLFilterBase()
>>> f.setContentHandler(Handler())
>>> f.endPrefixMapping('p')
p
";

static START_ELEMENT_DOC: &CStr = cr#"startElement(name, attrs)

Pass the event on to the content handler.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> f = exi.sax.XMLFilterBase()
>>> f.setContentHandler(exi.sax.XMLGenerator(buf, 'utf-8'))
>>> f.startElement('a', {'x': '1'})
>>> f.endElement('a')
>>> f.endDocument()
>>> buf.getvalue()
'<a x="1"/>'
"#;

static END_ELEMENT_DOC: &CStr = c"endElement(name)

Pass the event on to the content handler.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> f = exi.sax.XMLFilterBase()
>>> f.setContentHandler(exi.sax.XMLGenerator(buf, 'utf-8'))
>>> f.startElement('a', {})
>>> f.endElement('a')
>>> f.endDocument()
>>> buf.getvalue()
'<a/>'
";

static START_ELEMENT_NS_DOC: &CStr = c"startElementNS(name, qname, attrs)

Pass the event on to the content handler.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> f = exi.sax.XMLFilterBase()
>>> f.setContentHandler(exi.sax.XMLGenerator(buf, 'utf-8'))
>>> f.startElementNS((None, 'a'), 'a', {})
>>> f.endElementNS((None, 'a'), 'a')
>>> f.endDocument()
>>> buf.getvalue()
'<a/>'
";

static END_ELEMENT_NS_DOC: &CStr = c"endElementNS(name, qname)

Pass the event on to the content handler.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> f = exi.sax.XMLFilterBase()
>>> f.setContentHandler(exi.sax.XMLGenerator(buf, 'utf-8'))
>>> f.startElementNS((None, 'a'), 'a', {})
>>> f.endElementNS((None, 'a'), 'a')
>>> f.endDocument()
>>> buf.getvalue()
'<a/>'
";

static CHARACTERS_DOC: &CStr = c"characters(content)

Pass the event on to the content handler.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> f = exi.sax.XMLFilterBase()
>>> f.setContentHandler(exi.sax.XMLGenerator(buf, 'utf-8'))
>>> f.startElement('a', {})
>>> f.characters('text')
>>> f.endElement('a')
>>> f.endDocument()
>>> buf.getvalue()
'<a>text</a>'
";

static IGNORABLE_WHITESPACE_DOC: &CStr = c"ignorableWhitespace(whitespace)

Pass the event on to the content handler.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> f = exi.sax.XMLFilterBase()
>>> f.setContentHandler(exi.sax.XMLGenerator(buf, 'utf-8'))
>>> f.startElement('a', {})
>>> f.ignorableWhitespace('  ')
>>> f.endElement('a')
>>> f.endDocument()
>>> buf.getvalue()
'<a>  </a>'
";

static PROCESSING_INSTRUCTION_DOC: &CStr = c"processingInstruction(target, data)

Pass the event on to the content handler.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> f = exi.sax.XMLFilterBase()
>>> f.setContentHandler(exi.sax.XMLGenerator(buf, 'utf-8'))
>>> f.startElement('a', {})
>>> f.processingInstruction('go', 'now')
>>> f.endElement('a')
>>> f.endDocument()
>>> buf.getvalue()
'<a><?go now?></a>'
";

static SKIPPED_ENTITY_DOC: &CStr = c"skippedEntity(name)

Pass the event on to the content handler.

>>> import exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def skippedEntity(self, name):
...         print(name)
>>> f = exi.sax.XMLFilterBase()
>>> f.setContentHandler(Handler())
>>> f.skippedEntity('nbsp')
nbsp
";

static ERROR_DOC: &CStr = c"error(exception)

Pass a recoverable error on to the error handler. Without one, raise it.

>>> import exi.sax
>>> exi.sax.XMLFilterBase().error(exi.sax.SAXException('recoverable'))
Traceback (most recent call last):
...
exi.sax.SAXException: recoverable
";

static FATAL_ERROR_DOC: &CStr = c"fatalError(exception)

Pass an error that ends the document on to the error handler. Without one,
raise it.

>>> import exi.sax
>>> class Errors(exi.sax.ErrorHandler):
...     def fatalError(self, exception):
...         print('line', exception.getLineNumber())
>>> f = exi.sax.XMLFilterBase()
>>> f.setErrorHandler(Errors())
>>> f.fatalError(exi.sax.SAXParseException('bad', None, exi.sax.Locator()))
line -1
";

static WARNING_DOC: &CStr = c"warning(exception)

Pass a warning on to the error handler. Without one, ignore it.

>>> import exi.sax
>>> class Errors(exi.sax.ErrorHandler):
...     def warning(self, exception):
...         print(exception)
>>> f = exi.sax.XMLFilterBase()
>>> f.warning(exi.sax.SAXException('minor'))
>>> f.setErrorHandler(Errors())
>>> f.warning(exi.sax.SAXException('minor'))
minor
";

static NOTATION_DECL_DOC: &CStr = c"notationDecl(name, publicId, systemId)

Pass the event on to the DTD handler.

>>> import exi.sax
>>> class Handler(exi.sax.DTDHandler):
...     def notationDecl(self, name, publicId, systemId):
...         print(name, systemId)
>>> f = exi.sax.XMLFilterBase()
>>> f.setDTDHandler(Handler())
>>> f.notationDecl('gif', None, 'gif.exe')
gif gif.exe
";

static UNPARSED_ENTITY_DECL_DOC: &CStr =
    c"unparsedEntityDecl(name, publicId, systemId, ndata)

Pass the event on to the DTD handler.

>>> import exi.sax
>>> class Handler(exi.sax.DTDHandler):
...     def unparsedEntityDecl(self, name, publicId, systemId, ndata):
...         print(name, systemId, ndata)
>>> f = exi.sax.XMLFilterBase()
>>> f.setDTDHandler(Handler())
>>> f.unparsedEntityDecl('logo', None, 'logo.gif', 'gif')
logo logo.gif gif
";

static RESOLVE_ENTITY_DOC: &CStr = c"resolveEntity(publicId, systemId)

Ask the entity resolver. Without one, return systemId.

>>> import exi.sax
>>> class Resolver(exi.sax.EntityResolver):
...     def resolveEntity(self, publicId, systemId):
...         return 'local/' + systemId
>>> f = exi.sax.XMLFilterBase()
>>> f.resolveEntity(None, 'a.dtd')
'a.dtd'
>>> f.setEntityResolver(Resolver())
>>> f.resolveEntity(None, 'a.dtd')
'local/a.dtd'
";

static METHODS: &[ExiPyMethodDef] = methods! {
    "getParent"(0) => |f: &FilterRepr, _| f.parent.get(), GET_PARENT_DOC;
    "setParent"(1) => |f: &FilterRepr, [parent]| {
        f.parent.set(HostRef::from_val(parent))
    }, SET_PARENT_DOC;
    "parse"(1) => parse, PARSE_DOC;
    "setDocumentLocator"(1, COUNT) => |f, args| {
        forward(f, c"setDocumentLocator", args)
    }, SET_DOCUMENT_LOCATOR_DOC;
    "startDocument"(0, COUNT) => |f, args| {
        forward(f, c"startDocument", args)
    }, START_DOCUMENT_DOC;
    "endDocument"(0, COUNT) => |f, args| {
        forward(f, c"endDocument", args)
    }, END_DOCUMENT_DOC;
    "startPrefixMapping"(2, COUNT) => |f, args| {
        forward(f, c"startPrefixMapping", args)
    }, START_PREFIX_MAPPING_DOC;
    "endPrefixMapping"(1, COUNT) => |f, args| {
        forward(f, c"endPrefixMapping", args)
    }, END_PREFIX_MAPPING_DOC;
    "startElement"(2, COUNT) => |f, args| {
        forward(f, c"startElement", args)
    }, START_ELEMENT_DOC;
    "endElement"(1, COUNT) => |f, args| {
        forward(f, c"endElement", args)
    }, END_ELEMENT_DOC;
    "startElementNS"(3, COUNT) => |f, args| {
        forward(f, c"startElementNS", args)
    }, START_ELEMENT_NS_DOC;
    "endElementNS"(2, COUNT) => |f, args| {
        forward(f, c"endElementNS", args)
    }, END_ELEMENT_NS_DOC;
    "characters"(1, COUNT) => |f, args| {
        forward(f, c"characters", args)
    }, CHARACTERS_DOC;
    "ignorableWhitespace"(1, COUNT) => |f, args| {
        forward(f, c"ignorableWhitespace", args)
    }, IGNORABLE_WHITESPACE_DOC;
    "processingInstruction"(2, COUNT) => |f, args| {
        forward(f, c"processingInstruction", args)
    }, PROCESSING_INSTRUCTION_DOC;
    "skippedEntity"(1, COUNT) => |f, args| {
        forward(f, c"skippedEntity", args)
    }, SKIPPED_ENTITY_DOC;
    "error"(1, COUNT) => |f, args| report(f, c"error", args), ERROR_DOC;
    "fatalError"(1, COUNT) => |f, args| {
        report(f, c"fatalError", args)
    }, FATAL_ERROR_DOC;
    "warning"(1, COUNT) => |f, args| {
        report(f, c"warning", args)
    }, WARNING_DOC;
    "notationDecl"(3, COUNT) => |f, args| {
        declare(f, c"notationDecl", args)
    }, NOTATION_DECL_DOC;
    "unparsedEntityDecl"(4, COUNT) => |f, args| {
        declare(f, c"unparsedEntityDecl", args)
    }, UNPARSED_ENTITY_DECL_DOC;
    "resolveEntity"(2, COUNT) => resolve_entity, RESOLVE_ENTITY_DOC;
};

/// Type descriptor for `exi.sax.XMLFilterBase`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!("XMLFilterBase"["parent"] => new),
    new_kw_names: keywords!("parent"),
    free_fn: Some(free::<FilterRepr>),
    init_fn: Some(method!("XMLFilterBase"["self"] => |f: &FilterRepr,
                                                     [this]| {
        f.self_ptr.set(this.ptr)
    })),
    base_type: &XMLReader::TYPE_DEF,
    methods: METHODS.as_ptr(),
    ..ExiPyTypeDef::new(c"XMLFilterBase", c"exi.sax.XMLFilterBase", DOC)
};
