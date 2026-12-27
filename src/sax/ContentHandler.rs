use core::ffi::CStr;

use crate::call::{free, ignore};
use crate::ffi::{ExiPyMethodDef, ExiPyTypeDef};
use crate::value::ExiPyVal;

static DOC: &CStr = cr#"ContentHandler()

Interface for receiving logical document content events.

>>> import exi.sax
>>> class MyHandler(exi.sax.ContentHandler):
...     def __init__(self):
...         self.events = []
...     def startElement(self, name, attrs):
...         self.events.append(('start', name, dict(attrs.items())))
...     def characters(self, content):
...         self.events.append(('text', content))
...     def endElement(self, name):
...         self.events.append(('end', name))
>>> h = MyHandler()
>>> exi.sax.parseString('<a x="1">hi</a>', h)
>>> h.events
[('start', 'a', {'x': '1'}), ('text', 'hi'), ('end', 'a')]
"#;

static SET_LOCATOR_DOC: &CStr = cr#"setDocumentLocator(locator)

Receive an object for locating the origin of SAX document events.

>>> import exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def setDocumentLocator(self, locator):
...         self.locator = locator
...     def startElement(self, name, attrs):
...         print(name, self.locator.getLineNumber())
>>> exi.sax.parseString('<a>\n<b/></a>', Handler())
a 1
b 2
"#;

static START_DOC_DOC: &CStr = c"startDocument()

Receive notification of the beginning of a document.

>>> import exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def startDocument(self):
...         print('start')
>>> exi.sax.parseString('<a/>', Handler())
start
";

static END_DOC_DOC: &CStr = c"endDocument()

Receive notification of the end of a document.

>>> import exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def endDocument(self):
...         print('end')
>>> exi.sax.parseString('<a/>', Handler())
end
";

static START_PREFIX_DOC: &CStr = cr#"startPrefixMapping(prefix, uri)

Begin the scope of a prefix-URI Namespace mapping.

>>> import io, exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def startPrefixMapping(self, prefix, uri):
...         print(prefix, uri)
>>> r = exi.sax.make_parser()
>>> r.setFeature(exi.sax.feature_namespaces, True)
>>> r.setContentHandler(Handler())
>>> r.parse(io.StringIO('<p:a xmlns:p="urn:p"/>'))
p urn:p
"#;

static END_PREFIX_DOC: &CStr = cr#"endPrefixMapping(prefix)

End the scope of a prefix-URI mapping.

>>> import io, exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def endPrefixMapping(self, prefix):
...         print(prefix)
>>> r = exi.sax.make_parser()
>>> r.setFeature(exi.sax.feature_namespaces, True)
>>> r.setContentHandler(Handler())
>>> r.parse(io.StringIO('<p:a xmlns:p="urn:p"/>'))
p
"#;

static START_ELEM_DOC: &CStr = cr#"startElement(name, attrs)

Receive notification of the beginning of an element.

>>> import exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def startElement(self, name, attrs):
...         print(name, dict(attrs.items()))
>>> exi.sax.parseString('<a x="1"/>', Handler())
a {'x': '1'}
"#;

static END_ELEM_DOC: &CStr = c"endElement(name)

Receive notification of the end of an element.

>>> import exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def endElement(self, name):
...         print(name)
>>> exi.sax.parseString('<a><b/></a>', Handler())
b
a
";

static START_ELEM_NS_DOC: &CStr = cr#"startElementNS(name, qname, attrs)

Receive notification of the beginning of an element in namespace mode.

>>> import io, exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def startElementNS(self, name, qname, attrs):
...         print(name, qname, len(attrs))
>>> r = exi.sax.make_parser()
>>> r.setFeature(exi.sax.feature_namespaces, True)
>>> r.setContentHandler(Handler())
>>> r.parse(io.StringIO('<p:a xmlns:p="urn:p" x="1"/>'))
('urn:p', 'a') p:a 1
"#;

static END_ELEM_NS_DOC: &CStr = cr#"endElementNS(name, qname)

Receive notification of the end of an element in namespace mode.

>>> import io, exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def endElementNS(self, name, qname):
...         print(name, qname)
>>> r = exi.sax.make_parser()
>>> r.setFeature(exi.sax.feature_namespaces, True)
>>> r.setContentHandler(Handler())
>>> r.parse(io.StringIO('<p:a xmlns:p="urn:p"/>'))
('urn:p', 'a') p:a
"#;

static CHARS_DOC: &CStr = c"characters(content)

Receive notification of character data.

>>> import exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def characters(self, content):
...         print(content)
>>> exi.sax.parseString('<a>hello</a>', Handler())
hello
";

static IGNORABLE_WS_DOC: &CStr = c"ignorableWhitespace(whitespace)

Receive notification of ignorable whitespace in element content.

>>> import exi.sax
>>> exi.sax.ContentHandler().ignorableWhitespace('  ')
";

static PI_DOC: &CStr = c"processingInstruction(target, data)

Receive notification of a processing instruction.

>>> import exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def processingInstruction(self, target, data):
...         print(target, data)
>>> exi.sax.parseString('<a><?go now?></a>', Handler())
go now
";

static SKIPPED_ENTITY_DOC: &CStr = cr#"skippedEntity(name)

Receive notification of a skipped entity.

>>> import exi.sax
>>> class Handler(exi.sax.ContentHandler):
...     def skippedEntity(self, name):
...         print(name)
>>> exi.sax.parseString('<!DOCTYPE a SYSTEM "a.dtd"><a>&nbsp;</a>', Handler())
nbsp
"#;

/// Why a handler method refused its arguments.
pub(super) const NONE: &CStr = c"method takes 0 arguments";
pub(super) const ONE: &CStr = c"method takes 1 argument";
pub(super) const TWO: &CStr = c"method takes 2 arguments";
pub(super) const THREE: &CStr = c"method takes 3 arguments";

static METHODS: &[ExiPyMethodDef] = methods! {
    "setDocumentLocator"(1, ONE) => ignore, SET_LOCATOR_DOC;
    "startDocument"(0, NONE) => ignore, START_DOC_DOC;
    "endDocument"(0, NONE) => ignore, END_DOC_DOC;
    "startPrefixMapping"(2, TWO) => ignore, START_PREFIX_DOC;
    "endPrefixMapping"(1, ONE) => ignore, END_PREFIX_DOC;
    "startElement"(2, TWO) => ignore, START_ELEM_DOC;
    "endElement"(1, ONE) => ignore, END_ELEM_DOC;
    "startElementNS"(3, THREE) => ignore, START_ELEM_NS_DOC;
    "endElementNS"(2, TWO) => ignore, END_ELEM_NS_DOC;
    "characters"(1, ONE) => ignore, CHARS_DOC;
    "ignorableWhitespace"(1, ONE) => ignore, IGNORABLE_WS_DOC;
    "processingInstruction"(2, TWO) => ignore, PI_DOC;
    "skippedEntity"(1, ONE) => ignore, SKIPPED_ENTITY_DOC;
};

/// Type descriptor for `exi.sax.ContentHandler`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!("ContentHandler"(0) => |_| ExiPyVal::object((), &TYPE_DEF)),
    free_fn: Some(free::<()>),
    methods: METHODS.as_ptr(),
    ..ExiPyTypeDef::new(c"ContentHandler", c"exi.sax.ContentHandler", DOC)
};
