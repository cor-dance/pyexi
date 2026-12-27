use core::ffi::CStr;

use crate::call::{free, ignore};
use crate::ffi::{ExiPyMethodDef, ExiPyTypeDef};
use crate::value::ExiPyVal;

use super::ContentHandler::{NONE, ONE, THREE};

static DOC: &CStr = c"LexicalHandler()

Optional SAX2 extension handler for lexical events (comments, DTD, CDATA).

>>> import exi.sax
>>> lh = exi.sax.LexicalHandler()
>>> lh.comment('a note')
";

static COMMENT_DOC: &CStr = c"comment(content)

Report an XML comment anywhere in the document.

>>> import io, exi.sax
>>> class Handler(exi.sax.LexicalHandler):
...     def comment(self, content):
...         print(content)
>>> r = exi.sax.make_parser()
>>> r.setProperty(exi.sax.property_lexical_handler, Handler())
>>> r.parse(io.StringIO('<a><!--hello--></a>'))
hello
";

static START_DTD_DOC: &CStr = cr#"startDTD(name, publicId, systemId)

Report the start of DTD declarations.

>>> import io, exi.sax
>>> class Handler(exi.sax.LexicalHandler):
...     def startDTD(self, name, publicId, systemId):
...         print(name, publicId, systemId)
>>> r = exi.sax.make_parser()
>>> r.setProperty(exi.sax.property_lexical_handler, Handler())
>>> r.parse(io.StringIO('<!DOCTYPE a SYSTEM "a.dtd"><a/>'))
a None a.dtd
"#;

static END_DTD_DOC: &CStr = c"endDTD()

Report the end of DTD declarations.

>>> import io, exi.sax
>>> class Handler(exi.sax.LexicalHandler):
...     def endDTD(self):
...         print('end')
>>> r = exi.sax.make_parser()
>>> r.setProperty(exi.sax.property_lexical_handler, Handler())
>>> r.parse(io.StringIO('<!DOCTYPE a><a/>'))
end
";

static START_ENTITY_DOC: &CStr = c"startEntity(name)

Report the beginning of an entity.

>>> import exi.sax
>>> exi.sax.LexicalHandler().startEntity('ext')
";

static END_ENTITY_DOC: &CStr = c"endEntity(name)

Report the end of an entity.

>>> import exi.sax
>>> exi.sax.LexicalHandler().endEntity('ext')
";

static START_CDATA_DOC: &CStr = c"startCDATA()

Report the start of a CDATA section.

>>> import exi.sax
>>> exi.sax.LexicalHandler().startCDATA()
";

static END_CDATA_DOC: &CStr = c"endCDATA()

Report the end of a CDATA section.

>>> import exi.sax
>>> exi.sax.LexicalHandler().endCDATA()
";

static METHODS: &[ExiPyMethodDef] = methods! {
    "comment"(1, ONE) => ignore, COMMENT_DOC;
    "startDTD"(3, THREE) => ignore, START_DTD_DOC;
    "endDTD"(0, NONE) => ignore, END_DTD_DOC;
    "startEntity"(1, ONE) => ignore, START_ENTITY_DOC;
    "endEntity"(1, ONE) => ignore, END_ENTITY_DOC;
    "startCDATA"(0, NONE) => ignore, START_CDATA_DOC;
    "endCDATA"(0, NONE) => ignore, END_CDATA_DOC;
};

/// Type descriptor for `exi.sax.LexicalHandler`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!("LexicalHandler"(0) => |_| ExiPyVal::object((), &TYPE_DEF)),
    free_fn: Some(free::<()>),
    methods: METHODS.as_ptr(),
    ..ExiPyTypeDef::new(c"LexicalHandler", c"exi.sax.LexicalHandler", DOC)
};
