use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{RefCell, RefMut};
use core::ffi::CStr;

use exi::exi2::{DocumentConfig, StreamConfig, StreamWriter};
use exi::{ErrorKind, Options, OwnedEvent};

use crate::call::free;
use crate::codec::{options_args, schema_arg};
use crate::exi2::{known_files, load_grammar_file, stream_config};
use crate::ffi::{ExiPyMethodDef, ExiPyTypeDef};
use crate::sax::engine::{Next, ParserEngine};
use crate::sax::host::{
    HostRef, as_bytes_val, call_method, has_attr, notify,
};
use crate::sax::version::Version;
use crate::value::{ExiPyVal, ExiPyValTag, PyError, PyResult};

use super::DOMException::InvalidStateErr;
use super::inner::{DomNodeHandle, OpenDocument, dom_err};
use super::serialize::{declaration, to_xml};
use super::Document;

static DOC: &CStr = cr#"DocumentStream(file=None, version=None, schema=None, known=(), skip_missing=False)

Reads documents from a binary file or writes them to it, one after another. An
EXI 2 stream holds any number of documents. XML and EXI 1.0 hold one, and are
used in the same way.

>>> import io, exi.dom
>>> file = io.BytesIO()
>>> stream = exi.dom.DocumentStream(file, version='exi2')
>>> for text in '<a>one</a>', '<a>two</a>':
...     stream.write(exi.dom.parseString(text))
>>> _ = file.seek(0)
>>> for document in exi.dom.DocumentStream(file, version='exi2'):
...     print(document.toxml())
<a>one</a>
<a>two</a>

version is the only format to read or write: 'xml1.0', 'xml1.1', 'exi1' or
'exi2'. Without it, the first bytes of the input tell which it is, except for
'exi2', which is still a draft. Documents are then written as EXI 1.0.

>>> stream = exi.dom.DocumentStream(io.BytesIO(b'<a/>'))
>>> [document.toxml() for document in stream]
['<a/>']

schema is XSD text or the bytes of an .exig file. EXI 1.0 does not contain it,
so both sides need it. An EXI 2 stream has it, unless known does too:

>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...     <xs:element name="n" type="xs:int"/></xs:schema>'''
>>> for version in 'exi1', 'exi2':
...     file = io.BytesIO()
...     stream = exi.dom.DocumentStream(file, version, schema=xsd)
...     stream.write(exi.dom.parseString('<n>7</n>'))
...     _ = file.seek(0)
...     stream = exi.dom.DocumentStream(file, version, schema=xsd)
...     print(stream.read().toxml())
<n>7</n>
<n>7</n>

known is for EXI 2, and lists the schemas that both sides have. The stream then
names them by their SHA-256. A document whose schema is not known is an error,
or is left out with skip_missing:

>>> file = io.BytesIO()
>>> stream = exi.dom.DocumentStream(file, version='exi2', known=[xsd])
>>> stream.write(exi.dom.parseString('<n>7</n>'), schema=xsd)
>>> stream.write(exi.dom.parseString('<a/>'))
>>> for options in {'known': [xsd]}, {'skip_missing': True}:
...     _ = file.seek(0)
...     stream = exi.dom.DocumentStream(file, version='exi2', **options)
...     print([document.toxml() for document in stream])
['<n>7</n>', '<a/>']
['<a/>']
>>> stream = exi.dom.DocumentStream(version='exi2', known=[], skip_missing=True)

Without a file, feed() takes the input as it arrives.
"#;

static READ_DOC: &CStr = c"read()

Return the next Document, or None after the last one. A file is read only as far
as the document needs, if it has read1(), as a socket's does.

>>> import io, exi.dom
>>> stream = exi.dom.DocumentStream(io.BytesIO(b'<a/>'))
>>> stream.read().toxml()
'<a/>'
>>> stream.read() is None
True

Without a file, or if its read() returns None, None can also mean that more
input is needed. After an error the stream cannot go on.
";

static FEED_DOC: &CStr = c"feed(data)

Take more input, for a stream without a file. read() returns what is in it.

>>> import exi.dom
>>> stream = exi.dom.DocumentStream(version='exi2')
>>> stream.feed(b'\\x91\\x12\\x03\\x40')
>>> stream.read() is None
True
>>> stream.feed(b'\\x98\\x40')
>>> stream.read().toxml()
'<a/>'
";

static CLOSE_DOC: &CStr = c"close()

Say that no more input will come. XML does not end before that, because a
comment could follow. Input that was cut short is then an error.

>>> import exi.dom
>>> stream = exi.dom.DocumentStream()
>>> stream.feed('<a/>')
>>> stream.read() is None
True
>>> stream.close()
>>> stream.read().toxml()
'<a/>'

This does not close the file.
";

static WRITE_DOC: &CStr = cr#"write(document, schema=None, strict=False, coding='bit-packed', preserve=())

Write a Document. The options are those of Document.toexi(), and XML has none
of them. Without a schema, that of the stream is used.

>>> import io, exi.dom
>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...     <xs:element name="n" type="xs:int"/></xs:schema>'''
>>> file = io.BytesIO()
>>> stream = exi.dom.DocumentStream(file, version='exi2')
>>> for text in '<n>7</n>', '<n>8</n>':
...     stream.write(exi.dom.parseString(text), schema=xsd, strict=True)
>>> note = exi.dom.parseString('<a><!--note--></a>')
>>> stream.write(note, coding='compression', preserve=['comments'])
>>> _ = file.seek(0)
>>> stream = exi.dom.DocumentStream(file, version='exi2')
>>> [document.toxml() for document in stream]
['<n>7</n>', '<n>8</n>', '<a><!--note--></a>']

An EXI 2 stream has each schema only once. A document that cannot be written is
left out, and the stream can go on. Any other version takes one document:

>>> stream = exi.dom.DocumentStream(io.BytesIO(), version='xml1.0')
>>> stream.write(note)
>>> try:
...     stream.write(note)
... except exi.dom.InvalidStateErr:
...     print('only one')
only one
"#;

/// The input and the document that is being read.
struct Input {
    engine: ParserEngine,
    /// Input that is not parsed yet, from `at` on.
    buffer: Vec<u8>,
    at: usize,
    is_text: bool,
    closed: bool,
    failed: bool,
    tree: Option<OpenDocument>,
    config: StreamConfig,
}

/// What was written.
#[derive(Default)]
struct Output {
    /// The one document of XML or EXI 1.0 is written.
    done: bool,
    /// The file failed, so it may have a part of a document.
    failed: bool,
    /// For EXI 2. It holds what is not in the file yet.
    writer: Option<StreamWriter<Vec<u8>>>,
    /// The schemas in the stream, and their numbers.
    grammars: Vec<(Vec<u8>, u32)>,
    /// The SHA-256 of each schema that the reader has.
    known: Vec<[u8; 32]>,
}

pub struct State {
    file: Option<HostRef>,
    version: Option<Version>,
    schema: Option<Vec<u8>>,
    // Borrowed while the file runs, which refuses calls from it.
    input: RefCell<Input>,
    output: RefCell<Output>,
}

fn state_err(msg: &str) -> PyError {
    dom_err(&InvalidStateErr::TYPE_DEF, msg)
}

/// As `?`, but a stream has a state where a tree has a hierarchy.
fn stream_err(e: exi::Error) -> PyError {
    match e.kind() {
        ErrorKind::State => state_err(&format!("{e}")),
        _ => e.into(),
    }
}

impl Input {
    fn feed(&mut self, data: &[u8], is_text: bool) {
        self.buffer.drain(..self.at);
        self.at = 0;
        self.buffer.extend_from_slice(data);
        self.is_text |= is_text;
    }

    /// Reads one document, or returns `None` for lack of input.
    fn read(
        &mut self,
        version: Option<Version>,
        schema: Option<&[u8]>,
    ) -> exi::Result<Option<DomNodeHandle>> {
        let engine = &mut self.engine;
        if engine.is_new() {
            let (text, eof) = (self.is_text, self.closed);
            let config = &self.config;
            let start =
                engine.start(&self.buffer, text, eof, schema, version, config);
            // The engine keeps what it returns nothing for.
            self.buffer.clear();
            match start? {
                Some(head) => self.buffer = head,
                None => return Ok(None),
            }
        }
        loop {
            self.at += engine.feed(&self.buffer[self.at..]);
            let rest = &self.buffer[self.at..];
            if rest.is_empty() && self.closed {
                engine.end_input();
            }
            let event = match engine.next(version)? {
                Next::Event(event) => event,
                next => {
                    engine.check_end(rest)?;
                    if matches!(next, Next::End) || rest.is_empty() {
                        return Ok(None);
                    }
                    continue;
                }
            };
            let mut tree = match self.tree.take() {
                Some(tree) => tree,
                None => OpenDocument::new()?,
            };
            tree.event(&event.as_event())?;
            if matches!(event, OwnedEvent::EndDocument) {
                let document = tree.finish()?;
                document.doc.borrow_mut().xml11 = engine.is_xml11();
                return Ok(Some(document));
            }
            self.tree = Some(tree);
        }
    }
}

impl Output {
    /// The number of `schema` in an EXI 2 stream, which gets it if it
    /// does not have it yet.
    fn grammar(
        &mut self,
        writer: &mut StreamWriter<Vec<u8>>,
        schema: &[u8],
    ) -> exi::Result<u32> {
        if let Some((_, n)) = self.grammars.iter().find(|(s, _)| s == schema) {
            return Ok(*n);
        }
        let file = load_grammar_file(schema)?;
        let number = match self.known.contains(file.digest()) {
            true => writer.grammar_by_digest(&file)?,
            false => writer.grammar(&file)?,
        };
        self.grammars.push((schema.into(), number));
        Ok(number)
    }

    /// The octets that add a document to an EXI 2 stream.
    fn exi2(
        &mut self,
        document: &DomNodeHandle,
        schema: Option<&[u8]>,
        options: Options,
    ) -> exi::Result<Vec<u8>> {
        let mut writer = match self.writer.take() {
            Some(writer) => writer,
            None => StreamWriter::new(Vec::new())?,
        };
        let written = (|| {
            let number = match schema {
                Some(schema) => self.grammar(&mut writer, schema)?,
                None => 0,
            };
            let config = DocumentConfig::new(options)
                .grammar(number)
                .xml_1_1(document.is_xml11());
            writer.start_document(config)?;
            document.tree().write(&mut writer).inspect_err(|_| {
                // Its length comes first, so none of it is written.
                let _ = writer.cancel_document();
            })
        })();
        let octets = match written {
            Ok(()) => Ok(core::mem::take(writer.sink_mut())),
            Err(e) => Err(e),
        };
        self.writer = Some(writer);
        octets
    }
}

fn new(
    [file, version, schema, known, skip_missing]: &[ExiPyVal; 5],
) -> PyResult {
    let version = Version::reader_arg([version, known, skip_missing])?;
    let schema = schema_arg(schema)?.map(Vec::from);
    if schema.is_some() && version.is_some_and(|v| !v.is_exi()) {
        return Err(PyError::type_error(c"schema is for EXI, not for XML"));
    }
    let msg = c"DocumentStream() expected a binary file or None";
    let file = match file.given() {
        Some(file) if file.tag != ExiPyValTag::PyObj => {
            return Err(PyError::type_error(msg));
        }
        file => file.and_then(HostRef::from_val),
    };
    let known = known_files(known, stream_err)?;
    let digests = known.iter().map(|file| *file.digest()).collect();
    let input = Input {
        engine: ParserEngine::new(),
        buffer: Vec::new(),
        at: 0,
        is_text: false,
        closed: false,
        failed: false,
        tree: None,
        config: stream_config(known, skip_missing)?,
    };
    let output = Output { known: digests, ..Output::default() };
    let (input, output) = (RefCell::new(input), RefCell::new(output));
    let state = State { file, version, schema, input, output };
    Ok(ExiPyVal::object(state, &TYPE_DEF))
}

/// Refuses a call that the file makes while it is used.
fn part<T>(part: &RefCell<T>) -> PyResult<RefMut<'_, T>> {
    let msg = "the file cannot use the stream that called it";
    part.try_borrow_mut().map_err(|_| state_err(msg))
}

fn read(st: &State, _: &[ExiPyVal; 0]) -> PyResult {
    let mut input = part(&st.input)?;
    if input.failed {
        return Err(state_err("the stream stopped at an error"));
    }
    loop {
        match input.read(st.version, st.schema.as_deref()) {
            Ok(Some(document)) => return Ok(document.into_object()),
            Ok(None) => {}
            Err(e) => {
                input.failed = true;
                return Err(stream_err(e));
            }
        }
        let Some(file) = st.file.as_ref().filter(|_| !input.closed) else {
            return Ok(ExiPyVal::NONE);
        };
        // `read()` of a socket's file waits until it has all it asked
        // for, which may be after the next document.
        let method = match has_attr(file.as_ptr(), c"read1") {
            true => c"read1",
            false => c"read",
        };
        let chunk = call_method(file, method, &[ExiPyVal::int(65536)])?;
        let Some(chunk) = HostRef::from_val(&chunk) else {
            return Ok(ExiPyVal::NONE);
        };
        let Some(data) = as_bytes_val(&chunk) else {
            let msg = c"file.read() must return str or bytes";
            return Err(PyError::type_error(msg));
        };
        match data.as_bytes() {
            Some(bytes) if !bytes.is_empty() => {
                input.feed(bytes, data.is_text());
            }
            _ => input.closed = true,
        }
    }
}

fn feed(st: &State, [data]: &[ExiPyVal; 1]) -> PyResult<()> {
    let Some(bytes) = data.as_bytes() else {
        return Err(PyError::type_error(c"feed() expects str or bytes"));
    };
    if st.file.is_some() {
        return Err(state_err("the stream reads its file"));
    }
    let mut input = part(&st.input)?;
    if input.closed {
        return Err(state_err("the stream is closed"));
    }
    input.feed(bytes, data.is_text());
    Ok(())
}

fn close(st: &State, _: &[ExiPyVal; 0]) -> PyResult<()> {
    part(&st.input)?.closed = true;
    Ok(())
}

/// A document as XML in UTF-8.
fn xml(document: &DomNodeHandle, xml11: bool) -> exi::Result<String> {
    let xml = to_xml(&document.tree(), document.node, xml11)?;
    Ok(declaration(xml11, Some("utf-8")) + &xml)
}

fn write(
    st: &State,
    [document, schema, strict, coding, preserve]: &[ExiPyVal; 5],
) -> PyResult<()> {
    let msg = c"write() expected an exi.dom.Document";
    let document = DomNodeHandle::arg(document, &Document::TYPE_DEF, msg)?;
    let Some(file) = &st.file else {
        return Err(state_err("the stream has no file to write to"));
    };
    if has_attr(file.as_ptr(), c"newlines") {
        return Err(PyError::type_error(c"write() needs a binary file"));
    }
    let options = options_args([strict, coding, preserve])?;
    let version = st.version.unwrap_or(Version::EXI);
    let given = [schema, coding, preserve];
    if !version.is_exi()
        && (given.iter().any(|v| v.given().is_some())
            || strict.flag(c"strict must be bool")?)
    {
        let msg = c"schema, strict, coding and preserve are for EXI";
        return Err(PyError::type_error(msg));
    }
    let schema = schema_arg(schema)?.or(st.schema.as_deref());
    let mut output = part(&st.output)?;
    if output.failed {
        return Err(state_err("the stream broke off when its file failed"));
    }
    if output.done {
        return Err(state_err("only an EXI 2 stream has many documents"));
    }
    // The document is not in use any more when the file is.
    let octets = match version {
        Version::Xml10 => xml(document, false).map(String::into_bytes),
        Version::Xml11 => xml(document, true).map(String::into_bytes),
        Version::Exi1 => Document::encode(document, schema, options),
        Version::Exi2 => output.exi2(document, schema, options),
    }
    .map_err(stream_err)?;
    output.done = version != Version::Exi2;
    let written = notify(file, c"write", &[ExiPyVal::bytes(octets)]);
    output.failed = written.is_err();
    written
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "read"(0) => read, READ_DOC;
    "feed"(1) => feed, FEED_DOC;
    "close"(0) => close, CLOSE_DOC;
    "write"["document", "schema", "strict", "coding", "preserve"] => write,
        WRITE_DOC;
};

/// Type descriptor for `exi.dom.DocumentStream`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(
        "DocumentStream"["file", "version", "schema", "known", "skip_missing"] => new
    ),
    new_kw_names: keywords!(
        "file", "version", "schema", "known", "skip_missing"
    ),
    free_fn: Some(free::<State>),
    next_fn: getter!(|st: &State| read(st, &[])),
    methods: METHODS.as_ptr(),
    ..ExiPyTypeDef::new(c"DocumentStream", c"exi.dom.DocumentStream", DOC)
};
