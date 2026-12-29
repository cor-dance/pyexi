use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::ffi::CStr;

use exi::exi2::StreamConfig;

use crate::call::{free, ignore};
use crate::codec::schema_arg;
use crate::exi2::{known_files, stream_config};
use crate::ffi::{ExiPyMethodDef, ExiPyTypeDef};
use crate::value::{
    ExiPyErr, ExiPyVal, ExiPyValTag, PyError, PyResult,
};

use super::InputSource::{self, InputSourceState};
use super::SAXException;
use super::engine::{ParserEngine, Run};
use super::host::{HostRef, as_bytes_val, call_method};
use super::version::Version;

pub const FEATURE_NAMESPACES: &str = "http://xml.org/sax/features/namespaces";
pub const FEATURE_NAMESPACE_PREFIXES: &str =
    "http://xml.org/sax/features/namespace-prefixes";
pub const FEATURE_STRING_INTERNING: &str =
    "http://xml.org/sax/features/string-interning";
pub const FEATURE_VALIDATION: &str = "http://xml.org/sax/features/validation";
pub const FEATURE_EXTERNAL_GES: &str =
    "http://xml.org/sax/features/external-general-entities";
pub const FEATURE_EXTERNAL_PES: &str =
    "http://xml.org/sax/features/external-parameter-entities";

pub const PROPERTY_LEXICAL_HANDLER: &str =
    "http://xml.org/sax/properties/lexical-handler";
pub const PROPERTY_ENCODING: &str =
    "http://www.python.org/sax/properties/encoding";

/// The XSD text or `.exig` bytes that EXI input was written with.
pub const PROPERTY_SCHEMA: &str = "urn:libexi:sax:schema";

static DOC: &CStr = c"XMLReader(version=None, known=(), skip_missing=False)

Interface for reading an XML or EXI document using SAX callbacks. The first
bytes of the input tell which it is.

>>> import io, exi.sax
>>> class Counter(exi.sax.ContentHandler):
...     def __init__(self):
...         self.count = 0
...     def startElement(self, name, attrs):
...         self.count += 1
>>> reader = exi.sax.XMLReader()
>>> h = Counter()
>>> reader.setContentHandler(h)
>>> reader.parse(io.BytesIO(b'<a><b/><c/></a>'))
>>> h.count
3

version is the only format to read: 'xml1.0', 'xml1.1', 'exi1' or 'exi2'. Any
other input is an error. Without it, the input may be all of these but 'exi2',
which is still a draft.

>>> reader = exi.sax.XMLReader(version='exi1')
>>> try:
...     reader.parse(io.BytesIO(b'<a/>'))
... except exi.sax.SAXParseException:
...     print('not EXI')
not EXI

An EXI 2 stream can have many documents, each with a startDocument() and
endDocument():

>>> packets = io.BytesIO()
>>> generator = exi.sax.EXIGenerator(packets, version='exi2')
>>> for text in '<a/>', '<a><b/></a>':
...     exi.sax.parseString(text, generator)
>>> reader = exi.sax.XMLReader(version='exi2')
>>> reader.setContentHandler(h)
>>> _ = packets.seek(0)
>>> reader.parse(packets)
>>> h.count
6

known has the schemas that an EXI 2 stream may name by their SHA-256, each XSD
text or the bytes of an .exig file. skip_missing leaves out the documents whose
schema is not known, which are an error without it:

>>> reader = exi.sax.XMLReader(version='exi2', known=[], skip_missing=True)
";

static PARSE_DOC: &CStr = cr#"parse(source)

Parse an XML or EXI document from a filename, InputSource, or file-like object.

>>> import io, exi.sax
>>> buf = io.StringIO()
>>> r = exi.sax.XMLReader()
>>> r.setContentHandler(exi.sax.XMLGenerator(buf, 'utf-8'))
>>> r.parse(io.StringIO('<root/>'))
>>> buf.getvalue()
'<?xml version="1.0" encoding="utf-8"?>\n<root/>'
"#;

static GET_CH_DOC: &CStr = c"getContentHandler()

Return the current ContentHandler.

>>> import exi.sax
>>> r = exi.sax.XMLReader()
>>> r.getContentHandler() is None
True
";

static SET_CH_DOC: &CStr = c"setContentHandler(handler)

Set the current ContentHandler.

>>> import exi.sax
>>> r = exi.sax.XMLReader()
>>> h = exi.sax.ContentHandler()
>>> r.setContentHandler(h)
>>> r.getContentHandler() is h
True
";

static GET_DTD_DOC: &CStr = c"getDTDHandler()

Return the current DTDHandler.

>>> import exi.sax
>>> exi.sax.XMLReader().getDTDHandler() is None
True
";

static SET_DTD_DOC: &CStr = c"setDTDHandler(handler)

Set the current DTDHandler.

>>> import exi.sax
>>> r = exi.sax.XMLReader()
>>> d = exi.sax.DTDHandler()
>>> r.setDTDHandler(d)
>>> r.getDTDHandler() is d
True
";

static GET_ER_DOC: &CStr = c"getEntityResolver()

Return the current EntityResolver.

>>> import exi.sax
>>> exi.sax.XMLReader().getEntityResolver() is None
True
";

static SET_ER_DOC: &CStr = c"setEntityResolver(resolver)

Set the current EntityResolver.

>>> import exi.sax
>>> r = exi.sax.XMLReader()
>>> er = exi.sax.EntityResolver()
>>> r.setEntityResolver(er)
>>> r.getEntityResolver() is er
True
";

static GET_EH_DOC: &CStr = c"getErrorHandler()

Return the current ErrorHandler.

>>> import exi.sax
>>> exi.sax.XMLReader().getErrorHandler() is None
True
";

static SET_EH_DOC: &CStr = c"setErrorHandler(handler)

Set the current ErrorHandler.

>>> import exi.sax
>>> r = exi.sax.XMLReader()
>>> eh = exi.sax.ErrorHandler()
>>> r.setErrorHandler(eh)
>>> r.getErrorHandler() is eh
True
";

static SET_LOCALE_DOC: &CStr = c"setLocale(locale)

Allow an application to set the locale for errors and warnings.

>>> import exi.sax
>>> exi.sax.XMLReader().setLocale('en_US')
";

static GET_FEATURE_DOC: &CStr = c"getFeature(name)

Return the current setting for feature 'name'.

>>> import exi.sax
>>> r = exi.sax.XMLReader()
>>> r.getFeature('http://xml.org/sax/features/namespaces')
False
";

static SET_FEATURE_DOC: &CStr = c"setFeature(name, state)

Set the state of feature 'name'.

>>> import exi.sax
>>> r = exi.sax.XMLReader()
>>> r.setFeature('http://xml.org/sax/features/namespaces', True)
>>> r.getFeature('http://xml.org/sax/features/namespaces')
True
";

static GET_PROPERTY_DOC: &CStr = c"getProperty(name)

Return the current value for property 'name'.

>>> import exi.sax
>>> r = exi.sax.XMLReader()
>>> r.getProperty('http://xml.org/sax/properties/lexical-handler') is None
True
";

static SET_PROPERTY_DOC: &CStr = cr#"setProperty(name, value)

Set the value of property 'name'. property_schema is the schema that EXI
input was written with: XSD text, or the bytes of an .exig file. An EXI 2 stream
may name it by its SHA-256.

>>> import exi.sax
>>> r = exi.sax.XMLReader()
>>> lh = exi.sax.LexicalHandler()
>>> r.setProperty('http://xml.org/sax/properties/lexical-handler', lh)
>>> r.getProperty('http://xml.org/sax/properties/lexical-handler') is lh
True

>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...     <xs:element name="n" type="xs:int"/></xs:schema>'''
>>> import io, exi.dom
>>> packet = exi.dom.parseString('<n>7</n>').toexi(schema=xsd)
>>> buf = io.StringIO()
>>> r.setContentHandler(exi.sax.XMLGenerator(buf, 'utf-8'))
>>> r.setProperty(exi.sax.property_schema, xsd)
>>> r.parse(io.BytesIO(packet))
>>> buf.getvalue()
'<?xml version="1.0" encoding="utf-8"?>\n<n>7</n>'
"#;

#[derive(Default)]
pub struct XMLReaderState {
    pub content_handler: Setting<Option<HostRef>>,
    pub dtd_handler: Setting<Option<HostRef>>,
    pub entity_resolver: Setting<Option<HostRef>>,
    pub error_handler: Setting<Option<HostRef>>,
    pub lexical_handler: Setting<Option<HostRef>>,
    pub feature_namespaces: Setting<bool>,
    pub feature_namespace_prefixes: Setting<bool>,
    pub encoding: Setting<Option<String>>,
    pub schema: Setting<Option<Vec<u8>>>,
    pub system_id: Setting<Option<String>>,
    pub public_id: Setting<Option<String>>,
    /// The only format to read, or `None` to detect it.
    pub(super) version: Option<Version>,
    /// For EXI 2.
    pub(super) stream: StreamConfig,
    /// The document so far, between two calls of `feed()`.
    pub(super) engine: Cell<Option<ParserEngine>>,
    pub(super) running: Cell<bool>,
}

/// What a handler may change while the parser that called it runs.
#[derive(Default)]
pub struct Setting<T>(RefCell<T>);

impl<T: Clone> Setting<T> {
    pub fn new(value: T) -> Self {
        Self(RefCell::new(value))
    }

    pub fn get(&self) -> T {
        self.0.borrow().clone()
    }

    pub fn set(&self, value: T) {
        // The old value drops after the borrow. That may run Python code.
        drop(self.0.replace(value));
    }
}

type State = XMLReaderState;

impl XMLReaderState {
    /// Reads the arguments that all kinds of reader take.
    pub(super) fn from_args(
        [version, known, skip_missing]: [&ExiPyVal; 3],
    ) -> PyResult<Self> {
        let version = Version::reader_arg([version, known, skip_missing])?;
        let files = known_files(known, |e| SAXException::error(&e))?;
        let stream = stream_config(files, skip_missing)?;
        Ok(Self { version, stream, ..Self::default() })
    }

    pub fn into_object(self) -> ExiPyVal {
        ExiPyVal::object(self, &TYPE_DEF)
    }

    /// Parses more input, which `feed` passes to the parser.
    pub(super) fn feed(&self, data: &[u8], is_text: bool) -> PyResult<()> {
        let mut run = Run::new(self)?;
        let result = run.feed_bytes(data, is_text, false);
        run.keep();
        result
    }

    /// Parses the last of the input and gets ready for another
    /// document.
    pub(super) fn finish(&self, data: &[u8], is_text: bool) -> PyResult<()> {
        Run::new(self)?.feed_bytes(data, is_text, true)
    }

    pub(super) fn reset(&self) -> PyResult<()> {
        Run::new(self).map(drop)
    }

    /// Parses an `InputSource`, a filename or an object with `read()`.
    pub fn parse_source(&self, source: &ExiPyVal) -> PyResult<()> {
        self.reset()?;
        if source.has_handle(&InputSource::TYPE_DEF) {
            let source = unsafe { &*source.ptr.cast::<InputSourceState>() };
            self.system_id.set(source.system_id.clone());
            self.public_id.set(source.public_id.clone());
            let encoding = source.encoding.clone();
            let streams = [&source.byte_stream, &source.char_stream];
            if let Some(stream) = streams.into_iter().flatten().next().cloned()
            {
                // Cloned, because a handler may change the source.
                return self.parse_stream(&stream, encoding);
            }
            if let Some(path) = self.system_id.get() {
                return self.parse_file(&path, encoding);
            }
            return Err(PyError::new(
                ExiPyErr::ValueError,
                c"InputSource has no stream or systemId",
            ));
        }
        if let Some(path) = source.as_utf8() {
            self.system_id.set(Some(path.into()));
            return self.parse_file(path, None);
        }
        match source.tag {
            ExiPyValTag::PyObj => HostRef::from_val(source),
            _ => None,
        }
        .ok_or(PyError::type_error(
            c"parse() expected filename, InputSource, or file-like object",
        ))
        .and_then(|stream| self.parse_stream(&stream, None))
    }

    fn parse_file(
        &self,
        path: &str,
        encoding: Option<String>,
    ) -> PyResult<()> {
        let bytes = std::fs::read(path)
            .map_err(|_| PyError::runtime(c"failed to read file"))?;
        Run::new(self)?.encoded(encoding).feed_bytes(&bytes, false, true)
    }

    /// Parses what `stream.read()` returns until it is empty or `None`.
    fn parse_stream(
        &self,
        stream: &HostRef,
        encoding: Option<String>,
    ) -> PyResult<()> {
        let mut run = Run::new(self)?.encoded(encoding);
        loop {
            let chunk = call_method(stream, c"read", &[ExiPyVal::int(65536)])?;
            let Some(chunk) = HostRef::from_val(&chunk) else {
                return run.feed_bytes(&[], false, true);
            };
            let Some(val) = as_bytes_val(&chunk) else {
                let msg = c"stream.read() must return str or bytes";
                return Err(PyError::type_error(msg));
            };
            let bytes = val.as_bytes().unwrap_or(&[]);
            run.feed_bytes(bytes, val.is_text(), bytes.is_empty())?;
            if bytes.is_empty() {
                return Ok(());
            }
        }
    }
}

const FEATURE: &CStr = c"feature not recognized";
const PROPERTY: &CStr = c"property not recognized";

fn get_feature(st: &State, [name]: &[ExiPyVal; 1]) -> PyResult<bool> {
    match name.text(c"expected str feature name")? {
        FEATURE_NAMESPACES => Ok(st.feature_namespaces.get()),
        FEATURE_NAMESPACE_PREFIXES => Ok(st.feature_namespace_prefixes.get()),
        FEATURE_STRING_INTERNING => Ok(true),
        FEATURE_VALIDATION | FEATURE_EXTERNAL_GES | FEATURE_EXTERNAL_PES => {
            Ok(false)
        }
        _ => Err(PyError::new(ExiPyErr::SaxNotRecognized, FEATURE)),
    }
}

fn set_feature(st: &State, [name, state]: &[ExiPyVal; 2]) -> PyResult<()> {
    let refuse = |msg| Err(PyError::new(ExiPyErr::SaxNotSupported, msg));
    let name = name.text(c"expected str feature name")?;
    let state = state.flag(c"expected bool state")?;
    match name {
        FEATURE_NAMESPACES => st.feature_namespaces.set(state),
        FEATURE_NAMESPACE_PREFIXES => st.feature_namespace_prefixes.set(state),
        FEATURE_STRING_INTERNING if !state => {
            return refuse(c"string-interning cannot be disabled");
        }
        FEATURE_VALIDATION | FEATURE_EXTERNAL_GES | FEATURE_EXTERNAL_PES
            if state =>
        {
            return refuse(c"feature is not supported");
        }
        FEATURE_STRING_INTERNING
        | FEATURE_VALIDATION
        | FEATURE_EXTERNAL_GES
        | FEATURE_EXTERNAL_PES => {}
        _ => return Err(PyError::new(ExiPyErr::SaxNotRecognized, FEATURE)),
    }
    Ok(())
}

fn get_property(st: &State, [name]: &[ExiPyVal; 1]) -> PyResult {
    match name.text(c"expected str property name")? {
        PROPERTY_LEXICAL_HANDLER => Ok(st.lexical_handler.get().into()),
        PROPERTY_ENCODING => Ok(st.encoding.get().into()),
        PROPERTY_SCHEMA => Ok(st.schema.get().map(ExiPyVal::bytes).into()),
        _ => Err(PyError::new(ExiPyErr::SaxNotRecognized, PROPERTY)),
    }
}

fn set_property(
    st: &State,
    [name, value]: &[ExiPyVal; 2],
) -> PyResult<()> {
    match name.text(c"expected str property name")? {
        PROPERTY_LEXICAL_HANDLER => {
            st.lexical_handler.set(HostRef::from_val(value));
        }
        PROPERTY_ENCODING => {
            if value.given().is_some_and(|v| v.as_bytes().is_none()) {
                let msg = c"expected str or None for encoding";
                return Err(PyError::type_error(msg));
            }
            st.encoding.set(value.as_utf8().map(String::from));
        }
        PROPERTY_SCHEMA => {
            st.schema.set(schema_arg(value)?.map(Vec::from));
        }
        _ => return Err(PyError::new(ExiPyErr::SaxNotRecognized, PROPERTY)),
    }
    Ok(())
}

fn new([version, known, skip_missing]: &[ExiPyVal; 3]) -> PyResult {
    let state = State::from_args([version, known, skip_missing])?;
    Ok(state.into_object())
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "parse"(1) => |st: &State, [source]| st.parse_source(source), PARSE_DOC;
    "getContentHandler"(0) => |st: &State, _| {
        st.content_handler.get()
    }, GET_CH_DOC;
    "setContentHandler"(1) => |st: &State, [handler]| {
        st.content_handler.set(HostRef::from_val(handler))
    }, SET_CH_DOC;
    "getDTDHandler"(0) => |st: &State, _| st.dtd_handler.get(), GET_DTD_DOC;
    "setDTDHandler"(1) => |st: &State, [handler]| {
        st.dtd_handler.set(HostRef::from_val(handler))
    }, SET_DTD_DOC;
    "getEntityResolver"(0) => |st: &State, _| {
        st.entity_resolver.get()
    }, GET_ER_DOC;
    "setEntityResolver"(1) => |st: &State, [resolver]| {
        st.entity_resolver.set(HostRef::from_val(resolver))
    }, SET_ER_DOC;
    "getErrorHandler"(0) => |st: &State, _| {
        st.error_handler.get()
    }, GET_EH_DOC;
    "setErrorHandler"(1) => |st: &State, [handler]| {
        st.error_handler.set(HostRef::from_val(handler))
    }, SET_EH_DOC;
    "setLocale"(1) => ignore, SET_LOCALE_DOC;
    "getFeature"(1) => get_feature, GET_FEATURE_DOC;
    "setFeature"(2) => set_feature, SET_FEATURE_DOC;
    "getProperty"(1) => get_property, GET_PROPERTY_DOC;
    "setProperty"(2) => set_property, SET_PROPERTY_DOC;
};

/// Type descriptor for `exi.sax.XMLReader`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(
        "XMLReader"["version", "known", "skip_missing"] => new
    ),
    new_kw_names: keywords!("version", "known", "skip_missing"),
    free_fn: Some(free::<XMLReaderState>),
    methods: METHODS.as_ptr(),
    ..ExiPyTypeDef::new(c"XMLReader", c"exi.sax.XMLReader", DOC)
};
