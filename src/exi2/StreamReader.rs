use alloc::vec::Vec;
use core::cell::RefCell;
use core::ffi::CStr;

use exi::exi2::StreamReader;
use exi::{Event, Step};

use crate::call::free;
use crate::dom::inner::{DomNodeHandle, OpenDocument};
use crate::ffi::{ExiPyMethodDef, ExiPyPropDef, ExiPyTypeDef};
use crate::value::{ExiPyVal, ExiPyValTag, PyError, PyResult};

use super::{Exi2Error, stream_config};

static DOC: &CStr = cr#"StreamReader(known=(), skip_missing=False)

Reads the documents of an EXI 2 stream, which arrives in pieces of any size.

>>> import io, exi.dom, exi.exi2
>>> out = io.BytesIO()
>>> writer = exi.exi2.StreamWriter(out)
>>> writer.write(exi.dom.parseString('<a>one</a>'))
>>> writer.write(exi.dom.parseString('<a>two</a>'))
>>> reader = exi.exi2.StreamReader()
>>> for byte in out.getvalue():
...     reader.feed(bytes([byte]))
...     while document := reader.read():
...         print(document.toxml())
<a>one</a>
<a>two</a>
>>> reader.close()

known has the schemas that a stream may name by their SHA-256, each XSD text
or the bytes of an .exig file:

>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...     <xs:element name="n" type="xs:int"/></xs:schema>'''
>>> out = io.BytesIO()
>>> writer = exi.exi2.StreamWriter(out)
>>> number = writer.grammar(xsd, by_digest=True)
>>> writer.write(exi.dom.parseString('<n>7</n>'), grammar=number)
>>> writer.write(exi.dom.parseString('<a/>'))
>>> reader = exi.exi2.StreamReader(known=[xsd])
>>> reader.feed(out.getvalue())
>>> reader.read().toxml()
'<n>7</n>'

A document whose schema is not known is an Exi2Error. skip_missing leaves it
out instead, unless it was streamed:

>>> reader = exi.exi2.StreamReader(skip_missing=True)
>>> reader.feed(out.getvalue())
>>> reader.read().toxml()
'<a/>'
"#;

static FEED_DOC: &CStr = c"feed(data)

Take more bytes of the stream. read() returns what is in them.

>>> import exi.exi2
>>> reader = exi.exi2.StreamReader()
>>> reader.feed(b'\\x91\\x12\\x03\\x40')
>>> reader.read() is None
True
>>> reader.feed(b'\\x98\\x40')
>>> reader.read().toxml()
'<a/>'
";

static READ_DOC: &CStr = c"read()

Return the next exi.dom.Document, or None when more input is needed or the
stream has ended.

>>> import exi.exi2
>>> reader = exi.exi2.StreamReader()
>>> reader.feed(b'\\x91\\x12\\x03\\x40\\x98\\x40')
>>> reader.read().toxml()
'<a/>'
>>> reader.read() is None
True

After an Exi2Error the stream cannot go on.
";

static CLOSE_DOC: &CStr = c"close()

Say that no more input will come. Then call read() until it returns None: if
the stream was cut short, it raises an Exi2Error after the last document.

>>> import exi.exi2
>>> reader = exi.exi2.StreamReader()
>>> reader.feed(b'\\x91\\x12\\x03\\x40')
>>> reader.read() is None
True
>>> reader.close()
>>> try:
...     reader.read()
... except exi.exi2.Exi2Error:
...     print('cut short')
cut short
";

static GRAMMAR_DOC: &CStr = c"The grammar number of the document that read() last returned, or None.

>>> import exi.exi2
>>> reader = exi.exi2.StreamReader()
>>> reader.feed(b'\\x91\\x12\\x03\\x40\\x98\\x40')
>>> reader.grammar is None
True
>>> _ = reader.read()
>>> reader.grammar
0
";

static XML11_DOC: &CStr = c"True if the document that read() last returned is XML 1.1. Its toxml() is
XML 1.0 still, and refuses the control characters that only 1.1 allows.

>>> import exi.exi2
>>> reader = exi.exi2.StreamReader()
>>> reader.feed(b'\\x91\\x12\\x03\\x40\\x98\\x40')
>>> _ = reader.read()
>>> reader.xml11
False
";

struct Inner {
    reader: StreamReader,
    /// Input that the reader has not taken yet.
    input: Vec<u8>,
    closed: bool,
    /// The document that has started.
    tree: Option<OpenDocument>,
    grammar: Option<u32>,
    xml11: bool,
}

pub struct State(RefCell<Inner>);

impl Inner {
    fn read(&mut self) -> exi::Result<Option<DomNodeHandle>> {
        let mut at = 0;
        let result = self.read_from(&mut at);
        self.input.drain(..at);
        result
    }

    /// Reads one document. `at` is how much of `input` was taken.
    fn read_from(
        &mut self,
        at: &mut usize,
    ) -> exi::Result<Option<DomNodeHandle>> {
        loop {
            *at += self.reader.feed(&self.input[*at..]);
            let is_last = *at == self.input.len();
            if is_last && self.closed {
                self.reader.end_input();
            }
            loop {
                let event = match self.reader.next()? {
                    Step::Event(event, _) => event,
                    Step::NeedInput if !is_last => break,
                    Step::NeedInput | Step::End => return Ok(None),
                };
                let ended = matches!(event, Event::EndDocument);
                let mut tree = match self.tree.take() {
                    Some(tree) => tree,
                    None => OpenDocument::new()?,
                };
                tree.event(&event)?;
                if ended {
                    self.grammar = self.reader.grammar();
                    self.xml11 = self.reader.is_xml_1_1();
                    return tree.finish().map(Some);
                }
                self.tree = Some(tree);
            }
        }
    }
}

fn new(args: &[ExiPyVal; 2]) -> PyResult {
    let reader =
        StreamReader::new(stream_config(args)?).map_err(Exi2Error::error)?;
    let state = State(RefCell::new(Inner {
        reader,
        input: Vec::new(),
        closed: false,
        tree: None,
        grammar: None,
        xml11: false,
    }));
    Ok(ExiPyVal::object(state, &TYPE_DEF))
}

fn feed(State(inner): &State, [data]: &[ExiPyVal; 1]) -> PyResult<()> {
    let bytes = match data.tag {
        ExiPyValTag::Bytes => data.as_bytes(),
        _ => None,
    }
    .ok_or(PyError::type_error(c"feed() expects bytes"))?;
    let mut inner = inner.borrow_mut();
    if inner.closed {
        return Err(PyError::value_error(c"the reader is closed"));
    }
    inner.input.extend_from_slice(bytes);
    Ok(())
}

fn read(State(inner): &State, _: &[ExiPyVal; 0]) -> PyResult {
    // The borrow ends before anything calls Python.
    let document = inner.borrow_mut().read();
    let document = document.map_err(Exi2Error::error)?;
    Ok(document.map(DomNodeHandle::into_object).into())
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "feed"(1) => feed, FEED_DOC;
    "read"(0) => read, READ_DOC;
    "close"(0) => |State(inner): &State, _| {
        inner.borrow_mut().closed = true;
    }, CLOSE_DOC;
};

static PROPS: &[ExiPyPropDef] = props! {
    "grammar" => [|State(inner): &State| {
        inner.borrow().grammar.map(|n| n as isize)
    }], GRAMMAR_DOC;
    "xml11" => [|State(inner): &State| inner.borrow().xml11], XML11_DOC;
};

/// Type descriptor for `exi.exi2.StreamReader`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!("StreamReader"["known", "skip_missing"] => new),
    new_kw_names: keywords!("known", "skip_missing"),
    free_fn: Some(free::<State>),
    methods: METHODS.as_ptr(),
    props: PROPS.as_ptr(),
    ..ExiPyTypeDef::new(c"StreamReader", c"exi.exi2.StreamReader", DOC)
};
