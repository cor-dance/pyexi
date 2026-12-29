use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell, RefMut};
use core::ffi::CStr;

use exi::exi2::{DocumentConfig, StreamWriter};
use exi::{ErrorKind, Event, EventSink, Name, OwnedName};

use crate::call::free;
use crate::codec::build_options;
use crate::dom::Document;
use crate::dom::inner::DomNodeHandle;
use crate::ffi::{ExiPyMethodDef, ExiPyTypeDef};
use crate::sax::EXIGenerator;
use crate::sax::generator::{Generator, PyOutSink, Shared};
use crate::sax::host::{HostRef, dict_foreach, tuple2_parts};
use crate::value::{ExiPyVal, ExiPyValTag, PyError, PyResult};

use super::{Exi2Error, grammar_file};

static DOC: &CStr = c"StreamWriter(out)

Writes an EXI 2 stream to a binary file, starting with its version.

>>> import io, exi.dom, exi.exi2
>>> out = io.BytesIO()
>>> writer = exi.exi2.StreamWriter(out)
>>> writer.write(exi.dom.parseString('<a/>'))
>>> out.getvalue().hex(' ')
'91 12 03 40 98 40'
";

static GRAMMAR_DOC: &CStr = cr#"grammar(schema, by_digest=False)

Add a grammar to the stream and return its number, from 1 on. schema is XSD
text or the bytes of an .exig file.

>>> import io, exi.dom, exi.exi2
>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...     <xs:element name="n" type="xs:int"/></xs:schema>'''
>>> out = io.BytesIO()
>>> writer = exi.exi2.StreamWriter(out)
>>> writer.grammar(xsd)
1

by_digest sends the SHA-256 of the .exig file and not the file, for a reader
that has it already:

>>> writer.grammar(xsd, by_digest=True)
2
"#;

static WRITE_DOC: &CStr = cr#"write(document, grammar=0, strict=False, coding='bit-packed', preserve=(), xml11=None, streamed=False, embed=None)

Write an exi.dom.Document. grammar is a number that grammar() returned, or 0
for no schema. strict, coding and preserve are those of Document.toexi().

>>> import io, exi.dom, exi.exi2
>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...     <xs:element name="n" type="xs:int"/></xs:schema>'''
>>> out = io.BytesIO()
>>> writer = exi.exi2.StreamWriter(out)
>>> number = writer.grammar(xsd)
>>> document = exi.dom.parseString('<n>7</n>')
>>> writer.write(document, grammar=number, strict=True)
>>> document = exi.dom.parseString('<a><!--note--></a>')
>>> writer.write(document, coding='compression', preserve=['comments'])
>>> _ = out.seek(0)
>>> reader = exi.dom.DocumentStream(out, version='exi2')
>>> [document.toxml() for document in reader]
['<n>7</n>', '<a><!--note--></a>']

A document that cannot be written is an Exi2Error, and the stream goes on
without it:

>>> try:
...     writer.write(exi.dom.parseString('<n>x</n>'), grammar=number,
...                  strict=True)
... except exi.exi2.Exi2Error:
...     print('not an integer')
not an integer

xml11 says that the document is XML 1.1, or not. None goes by its xmlVersion.
streamed leaves out its length. That
takes less space, but a reader without the grammar cannot skip it, and an error
in it ends the stream:

>>> writer.write(document, xml11=True, streamed=True)

embed gives elements a grammar of their own where the document's grammar allows
any element. Its keys are (uri, localname):

>>> out = io.BytesIO()
>>> writer = exi.exi2.StreamWriter(out)
>>> number = writer.grammar(xsd)
>>> document = exi.dom.parseString('<a><n>7</n></a>')
>>> writer.write(document, embed={(None, 'n'): number})
>>> _ = out.seek(0)
>>> reader = exi.dom.DocumentStream(out, version='exi2')
>>> reader.read().toxml()
'<a><n>7</n></a>'
"#;

static GENERATOR_DOC: &CStr = c"generator(**options)

Start a document and return the exi.sax.EXIGenerator that writes it. Its
endDocument() ends the document. The options are those of write().

>>> import io, exi.dom, exi.exi2, exi.sax
>>> out = io.BytesIO()
>>> writer = exi.exi2.StreamWriter(out)
>>> exi.sax.parseString('<a>one</a>', writer.generator(streamed=True))
>>> exi.sax.parseString('<a>two</a>', writer.generator())
>>> _ = out.seek(0)
>>> reader = exi.dom.DocumentStream(out, version='exi2')
>>> [document.toxml() for document in reader]
['<a>one</a>', '<a>two</a>']
";

static CANCEL_DOC: &CStr = c"cancel()

Give up the document that generator() started. None of it is written. If it was
streamed, that is an Exi2Error, and the stream cannot go on.

>>> import io, exi.exi2
>>> out = io.BytesIO()
>>> writer = exi.exi2.StreamWriter(out)
>>> generator = writer.generator()
>>> generator.startElement('a', {})
>>> writer.cancel()
>>> out.getvalue()
b'\\x91'
";

static PADDING_DOC: &CStr = c"padding()

Write a byte that readers ignore, to keep a connection open.

>>> import io, exi.exi2
>>> out = io.BytesIO()
>>> exi.exi2.StreamWriter(out).padding()
>>> out.getvalue()
b'\\x91\\x00'
";

type Writer = StreamWriter<PyOutSink>;

pub struct State {
    writer: Rc<RefCell<Writer>>,
    /// The same file as the writer's.
    out: PyOutSink,
    /// Counts the documents, so that a generator writes only its own.
    document: Rc<Cell<u64>>,
}

/// Where the generator of one document writes.
struct DocumentSink {
    writer: Rc<RefCell<Writer>>,
    current: Rc<Cell<u64>>,
    document: u64,
}

impl EventSink for DocumentSink {
    fn event(&mut self, event: &Event<'_>) -> exi::Result<()> {
        let state = |msg| exi::Error::new(ErrorKind::State, msg);
        if self.current.get() != self.document {
            return Err(state("the document of this generator has ended"));
        }
        let writer = self.writer.try_borrow_mut();
        writer.map_err(|_| state(BUSY))?.event(event)
    }
}

const BUSY: &str = "write() cannot use the stream that called it";

impl State {
    /// Refuses a call from the file's `write()`.
    fn writer(&self) -> PyResult<RefMut<'_, Writer>> {
        let busy = || exi::Error::new(ErrorKind::State, BUSY);
        self.writer.try_borrow_mut().map_err(|_| Exi2Error::error(busy()))
    }

    /// Raises what the file's `write()` raised, or an `Exi2Error`.
    fn check<T>(&self, result: exi::Result<T>) -> PyResult<T> {
        result.map_err(|e| {
            self.out.take_raised().unwrap_or_else(|| Exi2Error::error(e))
        })
    }

    fn start(
        &self,
        options: &[ExiPyVal; 7],
        is_xml11: bool,
    ) -> PyResult<()> {
        let config = document_config(is_xml11, options)?;
        let started = self.writer()?.start_document(config);
        self.check(started)?;
        self.document.set(self.document.get() + 1);
        Ok(())
    }
}

fn new([out]: &[ExiPyVal; 1]) -> PyResult {
    let msg = c"StreamWriter() expected a writable binary file";
    let out = out.given().and_then(HostRef::from_val);
    let out = PyOutSink::new(out.ok_or(PyError::type_error(msg))?);
    if out.is_text() {
        return Err(PyError::type_error(msg));
    }
    let writer = StreamWriter::new(out.clone()).map_err(|e| {
        out.take_raised().unwrap_or_else(|| Exi2Error::error(e))
    })?;
    let writer = Rc::new(RefCell::new(writer));
    let state = State { writer, out, document: Rc::default() };
    Ok(ExiPyVal::object(state, &TYPE_DEF))
}

fn number(value: &ExiPyVal, msg: &'static CStr) -> PyResult<u32> {
    let number = value.integer(msg)?;
    let msg = c"a grammar number is one that grammar() returned, or 0";
    number.try_into().map_err(|_| PyError::value_error(msg))
}

/// The names and grammar numbers in an `embed` argument.
fn embed_arg(embed: &ExiPyVal) -> PyResult<Vec<(OwnedName, u32)>> {
    let msg = c"embed must be a dict of (uri, localname) to grammar numbers";
    let Some(embed) = embed.given() else { return Ok(Vec::new()) };
    let dict = match embed.tag {
        ExiPyValTag::PyObj => HostRef::from_val(embed),
        _ => None,
    }
    .ok_or(PyError::type_error(msg))?;
    let entry = |key: &ExiPyVal, value: &ExiPyVal| {
        let (uri, local) =
            tuple2_parts(key).ok_or(PyError::type_error(msg))?;
        let uri = String::from(uri.opt_text(msg)?.unwrap_or(""));
        let name = Name::new(&uri, local.text(msg)?).to_owned();
        Ok((name, number(value, msg)?))
    };
    let mut names = Ok(Vec::new());
    dict_foreach(&dict, |key, value| {
        match (entry(key, value), &mut names) {
            (Ok(name), Ok(all)) => all.push(name),
            (Err(e), _) => names = Err(e),
            _ => {}
        }
        names.is_ok()
    })?;
    names
}

/// Reads the options of `write()` and `generator()`.
/// `is_xml11` is for a caller that does not say.
fn document_config(
    is_xml11: bool,
    [grammar, strict, coding, preserve, xml11, streamed, embed]: &[ExiPyVal;
         7],
) -> PyResult<DocumentConfig> {
    let options = build_options([strict, coding, preserve])?;
    let options = options.map_err(Exi2Error::error)?;
    let grammar = match grammar.set() {
        Some(grammar) => number(grammar, c"grammar must be int")?,
        None => 0,
    };
    let mut config = DocumentConfig::new(options)
        .grammar(grammar)
        .xml_1_1(match xml11.given() {
            Some(xml11) => xml11.flag(c"xml11 must be bool")?,
            None => is_xml11,
        });
    if streamed.flag(c"streamed must be bool")? {
        config = config.streamed();
    }
    for (name, grammar) in embed_arg(embed)? {
        config = config.embed(name, grammar);
    }
    Ok(config)
}

fn grammar(
    st: &State,
    [schema, by_digest]: &[ExiPyVal; 2],
) -> PyResult<isize> {
    let Some(schema) = schema.set() else {
        return Err(PyError::type_error(
            c"grammar() missing required argument: 'schema'",
        ));
    };
    let by_digest = by_digest.flag(c"by_digest must be bool")?;
    let file = grammar_file(schema, Exi2Error::error)?;
    let mut writer = st.writer()?;
    let number = match by_digest {
        true => writer.grammar_by_digest(&file),
        false => writer.grammar(&file),
    };
    drop(writer);
    st.check(number).map(|n| n as isize)
}

fn write(
    st: &State,
    [document, options @ ..]: &[ExiPyVal; 8],
) -> PyResult<()> {
    let msg = c"write() expected an exi.dom.Document";
    let document = DomNodeHandle::arg(document, &Document::TYPE_DEF, msg)?;
    st.start(options, document.is_xml11())?;
    let tree = document.tree();
    let mut writer = st.writer()?;
    let written = tree.write(&mut *writer);
    if written.is_err() {
        // The error to report is the first one. After a streamed
        // document this breaks the stream for good, as it must.
        let _ = writer.cancel_document();
    }
    drop((writer, tree));
    st.check(written)
}

fn generator(st: &State, options: &[ExiPyVal; 7]) -> PyResult {
    st.start(options, false)?;
    let sink = DocumentSink {
        writer: st.writer.clone(),
        current: st.document.clone(),
        document: st.document.get(),
    };
    let generator = Generator::new(sink, st.out.clone(), None);
    Ok(ExiPyVal::object(Shared::new(generator), &EXIGenerator::TYPE_DEF))
}

fn cancel(st: &State, _: &[ExiPyVal; 0]) -> PyResult<()> {
    let cancelled = st.writer()?.cancel_document();
    st.check(cancelled)
}

fn padding(st: &State, _: &[ExiPyVal; 0]) -> PyResult<()> {
    let written = st.writer()?.padding();
    st.check(written)
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "grammar"["schema", "by_digest"] => grammar, GRAMMAR_DOC;
    "write"["document", "grammar", "strict", "coding", "preserve", "xml11", "streamed", "embed"] => write,
        WRITE_DOC;
    "generator"["grammar", "strict", "coding", "preserve", "xml11", "streamed", "embed"] => generator,
        GENERATOR_DOC;
    "cancel"(0) => cancel, CANCEL_DOC;
    "padding"(0) => padding, PADDING_DOC;
};

/// Type descriptor for `exi.exi2.StreamWriter`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!("StreamWriter"(1) => new),
    free_fn: Some(free::<State>),
    methods: METHODS.as_ptr(),
    ..ExiPyTypeDef::new(c"StreamWriter", c"exi.exi2.StreamWriter", DOC)
};
