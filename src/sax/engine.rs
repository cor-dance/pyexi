//! The parser of an `XMLReader`: feeds it and turns its events into
//! calls on the Python handlers.

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::Cell;
use core::ffi::CStr;

use exi::exi2::{StreamConfig, StreamReader};
use exi::header::{Sniff, sniff};
use exi::xml::{XmlConfig, XmlReader};
use exi::{
    ErrorKind, OwnedEvent, OwnedValue, Position, Reader, ReaderConfig, Step,
};

use crate::codec::{OwnGrammars, end_of, leftover, lexical};
use crate::exi2::load_grammar_file;
use crate::value::{ExiPyErr, ExiPyVal, PyError, PyResult};

use super::Locator::{LocatorState, Place};
use super::SAXParseException;
use super::XMLReader::XMLReaderState;
use super::host::{Decoder, HostRef, new_exception, notify, raise_obj};
use super::scope::Scope;
use super::tag::{
    PendingStartTag, TagName, XMLNS, attributes, attributes_ns, or_none,
};
use super::version::Version;

/// The reader for the input, once its first bytes tell what it is.
enum Input {
    Unknown(Vec<u8>),
    Xml(Box<XmlReader<'static, 4096>>),
    Exi(Box<Reader<'static, 4096>>),
    /// Documents one after another, with their own grammars.
    Exi2(Box<StreamReader>),
}

/// What to do after a call to [`ParserEngine::next`].
pub(crate) enum Next {
    Event(OwnedEvent),
    NeedInput,
    End,
}

/// What [`ParserEngine::decode`] made of some input.
enum Decoded {
    AsItIs,
    Text(String),
    Bad(exi::Error),
}

/// EXI has no lines or columns, so those are -1.
fn place(at: Position) -> Place {
    match at.line {
        0 => (-1, -1),
        line => (line as isize, at.column as isize),
    }
}

/// A reader with the strings and grammars it borrows.
pub(crate) struct ParserEngine {
    // Before `grammars`, so it drops first.
    input: Input,
    grammars: Option<OwnGrammars>,
    /// What the source, or else `property_encoding`, says that `bytes`
    /// of XML are in.
    encoding: Option<String>,
    decoder: Option<Decoder>,
    pending: Option<PendingStartTag>,
    /// Where the event that a handler is told of ends. The document's
    /// `Locator` reads it.
    at: Rc<Cell<Place>>,
    scope: Scope,
    /// The qualified names of the open elements. EXI does not always
    /// keep a prefix, so an end tag repeats what the start tag had.
    open: Vec<String>,
    /// How many bytes the reader took.
    fed: u64,
    /// How many of them the document takes, once an EXI document has
    /// ended.
    end: Option<u64>,
    /// The input has an error. Nothing more can be read.
    failed: bool,
}

impl ParserEngine {
    pub(crate) fn new() -> Self {
        Self {
            input: Input::Unknown(Vec::new()),
            grammars: None,
            encoding: None,
            decoder: None,
            pending: None,
            at: Rc::new(Cell::new((-1, -1))),
            scope: Scope::default(),
            open: Vec::new(),
            fed: 0,
            end: None,
            failed: false,
        }
    }

    fn is_exi(&self) -> bool {
        matches!(self.input, Input::Exi(_) | Input::Exi2(_))
    }

    /// Takes input until it can tell XML from EXI. Returns the bytes to
    /// feed, or `None` to wait for more.
    pub(crate) fn start(
        &mut self,
        data: &[u8],
        is_text: bool,
        eof: bool,
        schema: Option<&[u8]>,
        version: Option<Version>,
        stream: &StreamConfig,
    ) -> exi::Result<Option<Vec<u8>>> {
        let Input::Unknown(head) = &mut self.input else {
            return Ok(Some(data.into()));
        };
        head.extend_from_slice(data);
        let is_exi = match sniff(head) {
            Sniff::NeedMoreData if !eof => return Ok(None),
            Sniff::Exi { .. } => true,
            _ => false,
        };
        let head = core::mem::take(head);
        if let Some(other) = version.filter(|v| v.is_exi() != is_exi) {
            return Err(not_version(other));
        }
        if version == Some(Version::Exi2) {
            let mut config = stream.clone();
            if let Some(schema) = schema {
                config = config.known(load_grammar_file(schema)?);
            }
            let reader = StreamReader::new(config)?;
            self.input = Input::Exi2(Box::new(reader));
            return Ok(Some(head));
        }
        // XML text has no types that a schema could change here.
        let own = OwnGrammars::new(schema.filter(|_| is_exi))?;
        // SAFETY: `input` drops before `grammars`.
        let grammars = unsafe { own.get() };
        self.input = if is_exi {
            Input::Exi(Box::new(Reader::new(ReaderConfig::new(grammars))?))
        } else {
            let is_decoded = is_text || self.encoding.is_some();
            let config = XmlConfig::new()
                .report_doctype(true)
                .ignore_declared_encoding(is_decoded);
            Input::Xml(Box::new(XmlReader::new(config, grammars)))
        };
        self.grammars = Some(own);
        Ok(Some(head))
    }

    /// The text of `data`, if this has to decode it.
    fn decode(&mut self, data: &[u8], eof: bool) -> PyResult<Decoded> {
        let (Some(encoding), Input::Xml(reader)) =
            (&self.encoding, &self.input)
        else {
            return Ok(Decoded::AsItIs);
        };
        if self.decoder.is_none() && !data.is_empty() {
            self.decoder = Some(Decoder::new(encoding)?);
        }
        let Some(decoder) = &self.decoder else {
            return Ok(Decoded::AsItIs);
        };
        Ok(match decoder.decode(data, eof)? {
            Some(text) => Decoded::Text(text),
            None => {
                let msg = "the input is not in the encoding given for it";
                let e = exi::Error::new(ErrorKind::Xml, msg);
                Decoded::Bad(e.at(reader.position()))
            }
        })
    }

    /// Feeds what fits and returns how much that was.
    pub(crate) fn feed(&mut self, data: &[u8]) -> usize {
        let n = match &mut self.input {
            Input::Unknown(_) => 0,
            Input::Xml(reader) => reader.feed(data),
            Input::Exi(reader) => reader.feed(data),
            Input::Exi2(reader) => reader.feed(data),
        };
        self.fed += n as u64;
        n
    }

    /// Refuses input after the document, `rest` too. `XmlReader` does
    /// that itself.
    pub(crate) fn check_end(&self, rest: &[u8]) -> exi::Result<()> {
        match self.end {
            Some(end) if self.fed + rest.len() as u64 > end => {
                Err(leftover(end))
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn end_input(&mut self) {
        match &mut self.input {
            Input::Unknown(_) => {}
            Input::Xml(reader) => reader.end_input(),
            Input::Exi(reader) => reader.end_input(),
            Input::Exi2(reader) => reader.end_input(),
        }
    }

    /// True until the first bytes tell what the input is.
    pub(crate) fn is_new(&self) -> bool {
        matches!(self.input, Input::Unknown(_))
    }

    /// Whether the document that just ended is XML 1.1.
    pub(crate) fn is_xml11(&self) -> bool {
        match &self.input {
            Input::Xml(reader) => reader.is_xml_1_1(),
            Input::Exi2(reader) => reader.is_xml_1_1(),
            Input::Unknown(_) | Input::Exi(_) => false,
        }
    }

    /// False if this is XML of another version. The reader knows its
    /// version from the second event on. An EXI reader checks its own.
    fn has_version(&self, version: Version, event: &OwnedEvent) -> bool {
        match &self.input {
            Input::Xml(reader)
                if !matches!(event, OwnedEvent::StartDocument) =>
            {
                reader.is_xml_1_1() == (version == Version::Xml11)
            }
            _ => true,
        }
    }

    /// Where the input that was read ends.
    fn position(&self) -> Place {
        match &self.input {
            Input::Xml(reader) => place(reader.position()),
            _ => (-1, -1),
        }
    }

    pub(crate) fn next(
        &mut self,
        version: Option<Version>,
    ) -> exi::Result<Next> {
        let step = match &mut self.input {
            Input::Unknown(_) => return Ok(Next::NeedInput),
            Input::Xml(reader) => reader.next()?,
            Input::Exi(reader) => reader.next()?,
            Input::Exi2(reader) => reader.next()?,
        };
        // Owned, because a handler may use this reader.
        let event = match step {
            Step::Event(event, _) => event.to_owned(),
            Step::NeedInput => return Ok(Next::NeedInput),
            Step::End => return Ok(Next::End),
        };
        if let Some(other) = version.filter(|v| !self.has_version(*v, &event))
        {
            return Err(not_version(other));
        }
        if let (OwnedEvent::EndDocument, Input::Exi(reader)) =
            (&event, &self.input)
        {
            self.end = Some(end_of(reader));
        }
        Ok(Next::Event(event))
    }
}

/// The error for input in another format than the only one to read.
fn not_version(version: Version) -> exi::Error {
    let msg = match version {
        Version::Xml10 => "the input is not XML 1.0",
        Version::Xml11 => "the input is not XML 1.1",
        Version::Exi1 | Version::Exi2 => "the input is not EXI",
    };
    let kind = match version.is_exi() {
        true => ErrorKind::Header,
        false => ErrorKind::Xml,
    };
    exi::Error::new(kind, msg)
}

/// Why an event was not delivered.
enum Failed {
    /// A value that has no text.
    Input(exi::Error),
    Python(PyError),
}

impl From<exi::Error> for Failed {
    fn from(e: exi::Error) -> Self {
        Self::Input(e)
    }
}

impl From<PyError> for Failed {
    fn from(e: PyError) -> Self {
        Self::Python(e)
    }
}

/// Calls a handler method, if there is a handler. `args` makes the
/// arguments, which the call takes over.
fn send<const N: usize>(
    handler: &Option<HostRef>,
    method: &CStr,
    args: impl FnOnce() -> [ExiPyVal; N],
) -> PyResult<()> {
    match handler {
        Some(handler) => notify(handler, method, &args()),
        None => Ok(()),
    }
}

/// One call that parses. It owns the document's state, so a handler can
/// use the parser's settings meanwhile, and nothing else.
pub(super) struct Run<'a> {
    reader: &'a XMLReaderState,
    engine: ParserEngine,
}

impl Drop for Run<'_> {
    fn drop(&mut self) {
        self.reader.running.set(false);
    }
}

impl<'a> Run<'a> {
    pub(super) fn new(reader: &'a XMLReaderState) -> PyResult<Self> {
        if reader.running.replace(true) {
            let msg = c"a handler cannot run the parser that called it";
            return Err(PyError::new(ExiPyErr::SaxError, msg));
        }
        let engine = reader.engine.take().unwrap_or_else(ParserEngine::new);
        Ok(Self { reader, engine })
    }

    /// Reads `bytes` in the encoding that a source gives, if it does.
    pub(super) fn encoded(mut self, encoding: Option<String>) -> Self {
        self.engine.encoding = encoding;
        self
    }

    /// Keeps the document for the next call.
    pub(super) fn keep(mut self) {
        let engine = core::mem::replace(&mut self.engine, ParserEngine::new());
        self.reader.engine.set(Some(engine));
    }

    fn locator(&self, at: Rc<Cell<Place>>) -> ExiPyVal {
        let (public_id, system_id) =
            (self.reader.public_id.get(), self.reader.system_id.get());
        LocatorState { at, public_id, system_id }.into_object()
    }

    /// Parses `data`, the last of the input if `eof`, and calls the
    /// handlers. `is_text` is for what was a `str`.
    pub(super) fn feed_bytes(
        &mut self,
        data: &[u8],
        is_text: bool,
        eof: bool,
    ) -> PyResult<()> {
        let engine = &mut self.engine;
        if engine.failed {
            if self.reader.error_handler.get().is_some() {
                return Ok(());
            }
            let msg = c"the parser stopped at an error: call reset()";
            return Err(PyError::new(ExiPyErr::SaxError, msg));
        }
        let head;
        let mut data = data;
        if engine.is_new() {
            let schema = self.reader.schema.get();
            let given = engine.encoding.take();
            engine.encoding = given.or_else(|| self.reader.encoding.get());
            let (version, stream) = (self.reader.version, &self.reader.stream);
            let schema = schema.as_deref();
            match engine.start(data, is_text, eof, schema, version, stream) {
                Ok(Some(bytes)) => head = bytes,
                Ok(None) => return Ok(()),
                Err(e) => return self.fatal_error(e),
            }
            data = &head;
        }
        let text;
        if !is_text {
            match engine.decode(data, eof) {
                Ok(Decoded::AsItIs) => {}
                Ok(Decoded::Text(decoded)) => {
                    text = decoded;
                    data = text.as_bytes();
                }
                Ok(Decoded::Bad(e)) => return self.fatal_error(e),
                Err(e) => {
                    engine.failed = true;
                    return Err(e);
                }
            }
        }
        loop {
            let engine = &mut self.engine;
            if !data.is_empty() {
                let n = engine.feed(data);
                data = &data[n..];
            } else if eof {
                engine.end_input();
            }
            let event = match engine.next(self.reader.version) {
                Ok(Next::Event(event)) => event,
                Ok(next) => {
                    let ended = matches!(next, Next::End);
                    if ended {
                        self.flush_pending()?;
                    }
                    if let Err(e) = self.engine.check_end(data) {
                        return self.fatal_error(e);
                    }
                    if ended || (data.is_empty() && !eof) {
                        return Ok(());
                    }
                    continue;
                }
                Err(e) => return self.fatal_error(e),
            };
            match self.dispatch(event) {
                Err(Failed::Input(e)) => return self.fatal_error(e),
                Err(Failed::Python(e)) => return Err(e),
                Ok(()) => {}
            }
        }
    }

    /// Passes a `SAXParseException` to the error handler, or raises it.
    fn fatal_error(&mut self, e: exi::Error) -> PyResult<()> {
        self.engine.failed = true;
        let locator = self.locator(Rc::new(Cell::new(place(e.position()))));
        let exc = new_exception(
            &SAXParseException::TYPE_DEF,
            &[format!("{e}").into(), ExiPyVal::NONE, locator],
        )?;
        let Some(exc) = HostRef::from_val(&exc) else {
            return Err(PyError::new(ExiPyErr::SaxError, c"parse error"));
        };
        match self.reader.error_handler.get() {
            Some(handler) => notify(&handler, c"fatalError", &[exc.as_val()]),
            None => Err(raise_obj(exc.as_ptr())),
        }
    }

    /// Reports the start tag, now that its attributes are complete.
    fn flush_pending(&mut self) -> PyResult<()> {
        let engine = &mut self.engine;
        let Some(mut tag) = engine.pending.take() else { return Ok(()) };
        let declared = tag.declared.len();
        engine.scope.push(core::mem::take(&mut tag.declared));
        if engine.is_exi() {
            tag.qualify(&mut engine.scope);
        }
        engine.open.push(tag.name.qname.clone());
        for (prefix, uri) in &self.engine.scope.innermost()[declared..] {
            self.declare(&mut tag, prefix, uri)?;
        }
        let handler = &self.reader.content_handler.get();
        if handler.is_none() {
            return Ok(());
        }
        let qname = tag.name.qname.as_str();
        if !self.reader.feature_namespaces.get() {
            let attrs = attributes(&tag.attrs)?;
            return send(handler, c"startElement", || [qname.into(), attrs]);
        }
        let attrs = attributes_ns(&tag.attrs)?;
        let name = tag.name.expanded()?;
        let args = || [name.as_val(), qname.into(), attrs];
        send(handler, c"startElementNS", args)
    }

    fn dispatch(&mut self, event: OwnedEvent) -> Result<(), Failed> {
        // These belong to the start tag, or come before the first one.
        if !matches!(
            event,
            OwnedEvent::StartDocument
                | OwnedEvent::Namespace { .. }
                | OwnedEvent::Attribute(..)
                | OwnedEvent::Doctype { .. }
                | OwnedEvent::SelfContained
        ) {
            self.flush_pending()?;
        }
        self.engine.at.set(self.engine.position());
        let content = &self.reader.content_handler.get();
        let lexical_handler = &self.reader.lexical_handler.get();
        match event {
            OwnedEvent::StartDocument => {
                let locator = || [self.locator(self.engine.at.clone())];
                send(content, c"setDocumentLocator", locator)?;
                send(
                    &self.reader.content_handler.get(),
                    c"startDocument",
                    || [],
                )?
            }
            OwnedEvent::EndDocument => send(content, c"endDocument", || [])?,
            OwnedEvent::StartElement(name) => {
                let name = TagName::new(name.as_name());
                self.engine.pending = Some(PendingStartTag::new(name));
            }
            OwnedEvent::Namespace { prefix, uri, .. } => {
                if let Some(mut tag) = self.engine.pending.take() {
                    tag.declared.push(((&*prefix).into(), (&*uri).into()));
                    self.declare(&mut tag, &prefix, &uri)?;
                    self.engine.pending = Some(tag);
                }
            }
            OwnedEvent::Attribute(name, value) => {
                if let Some(tag) = &mut self.engine.pending {
                    if let OwnedValue::QName(name) = &value {
                        let name = TagName::new(name.as_name());
                        tag.qnames.push((tag.attrs.len(), name));
                    }
                    let name = TagName::new(name.as_name());
                    tag.attrs.push((name, lexical(&value.as_value())?));
                }
            }
            OwnedEvent::EndElement(name) => {
                self.end_element(TagName::new(name.as_name()))?
            }
            OwnedEvent::Characters(value) => {
                let text = lexical(&value.as_value())?;
                send(content, c"characters", || [text.into()])?
            }
            OwnedEvent::ProcessingInstruction { target, data } => {
                let args = || [(&*target).into(), (&*data).into()];
                send(content, c"processingInstruction", args)?
            }
            OwnedEvent::Comment(text) => {
                send(lexical_handler, c"comment", || [(&*text).into()])?
            }
            OwnedEvent::Doctype { name, public_id, system_id, .. } => {
                let args = || {
                    [(&*name).into(), or_none(&public_id), or_none(&system_id)]
                };
                send(lexical_handler, c"startDTD", args)?;
                send(&self.reader.lexical_handler.get(), c"endDTD", || [])?
            }
            OwnedEvent::EntityReference(name) => {
                send(content, c"skippedEntity", || [(&*name).into()])?
            }
            OwnedEvent::SelfContained => {}
        }
        Ok(())
    }

    /// Reports a namespace declaration, as an attribute too unless only
    /// the namespace events were asked for.
    fn declare(
        &self,
        tag: &mut PendingStartTag,
        prefix: &str,
        uri: &str,
    ) -> PyResult<()> {
        let namespaces = self.reader.feature_namespaces.get();
        if namespaces {
            let args = || [prefix.into(), uri.into()];
            send(
                &self.reader.content_handler.get(),
                c"startPrefixMapping",
                args,
            )?;
        }
        if !namespaces || self.reader.feature_namespace_prefixes.get() {
            let (local, qname) = match prefix {
                "" => ("xmlns", "xmlns".into()),
                prefix => (prefix, format!("xmlns:{prefix}")),
            };
            let uri_of_xmlns = if namespaces { XMLNS } else { "" };
            let (local, ns) = (local.into(), uri_of_xmlns.into());
            let name = TagName { uri: ns, local, qname };
            tag.attrs.push((name, uri.into()));
        }
        Ok(())
    }

    fn end_element(&mut self, mut name: TagName) -> PyResult<()> {
        let declared = self.engine.scope.pop();
        if let Some(qname) = self.engine.open.pop() {
            name.qname = qname;
        }
        let handler = &self.reader.content_handler.get();
        let qname = name.qname.as_str();
        if handler.is_none() {
            return Ok(());
        }
        if !self.reader.feature_namespaces.get() {
            return send(handler, c"endElement", || [qname.into()]);
        }
        let expanded = name.expanded()?;
        let args = || [expanded.as_val(), qname.into()];
        send(handler, c"endElementNS", args)?;
        for (prefix, _) in declared.iter().rev() {
            let args = || [prefix.as_str().into()];
            send(
                &self.reader.content_handler.get(),
                c"endPrefixMapping",
                args,
            )?;
        }
        Ok(())
    }
}
