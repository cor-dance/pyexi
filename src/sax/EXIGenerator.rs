use alloc::boxed::Box;
use core::ffi::CStr;

use exi::{Writer, WriterConfig};

use crate::call::{free, ignore};
use crate::codec::{OwnGrammars, options_args, schema_arg};
use crate::ffi::{ExiPyMethodDef, ExiPyTypeDef};
use crate::value::{ExiPyVal, PyError, PyResult};

use super::ContentHandler;
use super::SAXException;
use super::generator::{Generator, PyOutSink, Shared};
use super::host::HostRef;

static DOC: &CStr = cr#"EXIGenerator(out, schema=None, strict=False, coding='bit-packed', preserve=())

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

schema, strict, coding and preserve are those of exi.dom.Document.toexi().
Without 'comments' and 'pis' in preserve, comment() and
processingInstruction() write nothing.

A prefix in a name must be declared, by startPrefixMapping() or an xmlns
attribute. Any other is a SAXException, because EXI writes the URI.
"#;

fn new(
    [out, schema, strict, coding, preserve]: &[ExiPyVal; 5],
) -> PyResult {
    let msg = c"EXIGenerator() expected a writable binary file";
    let out = out.given().and_then(HostRef::from_val);
    let out = PyOutSink::new(out.ok_or(PyError::type_error(msg))?);
    if out.is_text() {
        return Err(PyError::type_error(msg));
    }
    let error = |e: exi::Error| SAXException::error(&e);
    let options = options_args([strict, coding, preserve])?;
    let grammars = OwnGrammars::new(schema_arg(schema)?).map_err(error)?;
    // SAFETY: `Generator` drops the writer before `grammars`.
    let config = WriterConfig::new(options, unsafe { grammars.get() });
    let writer = Writer::new(out.clone(), config).map_err(error)?;
    let keep = Some(Box::new(grammars) as _);
    let generator = Generator::new(writer, out, keep);
    Ok(ExiPyVal::object(Shared::new(generator), &TYPE_DEF))
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "startDocument"(0) => ignore,
        c"startDocument()\n\nDo nothing: the first element writes the EXI header.";
    "endDocument"(0) => |g: &Shared, _| g.with(|g| g.end_document()),
        c"endDocument()\n\nFinish the document and write what is left.";
    "startPrefixMapping"(2) => |g: &Shared, a| g.with(|g| g.start_prefix_mapping(a)),
        c"startPrefixMapping(prefix, uri)\n\nDeclare a prefix for the next element.";
    "endPrefixMapping"(1) => ignore,
        c"endPrefixMapping(prefix)\n\nDo nothing: a declaration ends with its element.";
    "startElement"(2) => |g: &Shared, a| g.with(|g| g.start_element(a)),
        c"startElement(name, attrs)\n\nWrite the start of an element.";
    "endElement"(1) => |g: &Shared, _| g.with(|g| g.end_element()),
        c"endElement(name)\n\nWrite the end of an element.";
    "startElementNS"(3) => |g: &Shared, a| g.with(|g| g.start_element_ns(a)),
        c"startElementNS(name, qname, attrs)\n\nWrite the start of an element, with name as (uri, localname).";
    "endElementNS"(2) => |g: &Shared, _| g.with(|g| g.end_element()),
        c"endElementNS(name, qname)\n\nWrite the end of an element.";
    "characters"(1) => |g: &Shared, a| g.with(|g| g.characters(a)),
        c"characters(content)\n\nWrite character data.";
    "ignorableWhitespace"(1) => |g: &Shared, a| g.with(|g| g.characters(a)),
        c"ignorableWhitespace(whitespace)\n\nWrite whitespace.";
    "processingInstruction"(2) => |g: &Shared, a| g.with(|g| g.processing_instruction(a)),
        c"processingInstruction(target, data)\n\nWrite a processing instruction, if preserve has 'pis'.";
    "comment"(1) => |g: &Shared, a| g.with(|g| g.comment(a)),
        c"comment(content)\n\nWrite a comment, if preserve has 'comments'.";
};

/// Type descriptor for `exi.sax.EXIGenerator`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(
        "EXIGenerator"["out", "schema", "strict", "coding", "preserve"] => new
    ),
    new_kw_names: keywords!("out", "schema", "strict", "coding", "preserve"),
    free_fn: Some(free::<Shared>),
    methods: METHODS.as_ptr(),
    base_type: &ContentHandler::TYPE_DEF,
    ..ExiPyTypeDef::new(c"EXIGenerator", c"exi.sax.EXIGenerator", DOC)
};
