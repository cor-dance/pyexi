//! What `XMLGenerator` and `EXIGenerator` share: handler calls in,
//! events out.

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use exi::coding::Sink;
use exi::{Error, ErrorKind, EventSink, Name};

use crate::value::{ExiPyErr, ExiPyVal, PyError, PyResult};

use super::AttributesImpl::{self, AttributesState};
use super::SAXException;
use super::host::{
    Encoder, HostRef, as_bytes_val, dict_foreach, has_attr, notify,
    tuple2_parts,
};
use super::scope::Scope;
use super::tag::XMLNS;

/// Writes to a Python file object.
#[derive(Clone)]
pub(crate) struct PyOutSink {
    out: HostRef,
    is_text: bool,
    /// For XML in `bytes`. EXI and UTF-8 need none.
    encoder: Option<Encoder>,
    /// What `write()` raised. libexi's error cannot hold it.
    raised: Rc<Cell<Option<PyError>>>,
}

impl PyOutSink {
    pub(crate) fn new(out: HostRef) -> Self {
        let is_text = has_attr(out.as_ptr(), c"newlines");
        Self { out, is_text, encoder: None, raised: Rc::default() }
    }

    /// Writes text in `encoding`. A text file has its own.
    pub(super) fn encoded(out: HostRef, encoding: &str) -> PyResult<Self> {
        let out = Self::new(out);
        let encoder = match out.is_text {
            true => None,
            false => Encoder::new(encoding)?,
        };
        Ok(Self { encoder, ..out })
    }

    pub(crate) fn is_text(&self) -> bool {
        self.is_text
    }

    /// What `write()` raised, if that is why an event failed.
    pub(crate) fn take_raised(&self) -> Option<PyError> {
        self.raised.take()
    }
}

impl PyOutSink {
    /// Writes what the encoder makes of `text`, the last there is if
    /// `end`.
    fn encode(
        &self,
        encoder: &Encoder,
        text: &str,
        end: bool,
    ) -> PyResult<()> {
        let Some(octets) = HostRef::from_val(&encoder.encode(text, end)?)
        else {
            return Ok(());
        };
        let is_empty = as_bytes_val(&octets).is_some_and(|v| v.len == 0);
        if is_empty {
            return Ok(());
        }
        notify(&self.out, c"write", &[octets.as_val()])
    }

    /// Keeps what Python raised for [`Generator::check`].
    fn written(&self, result: PyResult<()>) -> exi::Result<()> {
        result.map_err(|e| {
            self.raised.set(Some(e));
            Error::new(ErrorKind::Io, "write failed")
        })
    }

    /// Writes what the encoder still holds.
    fn finish(&self) -> exi::Result<()> {
        match &self.encoder {
            Some(encoder) => self.written(self.encode(encoder, "", true)),
            None => Ok(()),
        }
    }
}

impl Sink for PyOutSink {
    fn write(&mut self, octets: &[u8]) -> exi::Result<()> {
        if octets.is_empty() {
            return Ok(());
        }
        let text = || {
            core::str::from_utf8(octets)
                .map_err(|_| Error::new(ErrorKind::Io, "non-utf8 output"))
        };
        if let Some(encoder) = &self.encoder {
            return self.written(self.encode(encoder, text()?, false));
        }
        let val = if self.is_text {
            text()?.into()
        } else {
            ExiPyVal::borrowed_bytes(octets)
        };
        self.written(notify(&self.out, c"write", &[val]))
    }
}

/// The state of a generator.
pub(crate) struct Generator {
    // Before `_keep`, so it drops first.
    sink: Box<dyn EventSink>,
    /// The same file as the sink's.
    pub(super) out: PyOutSink,
    pending_ns: Vec<(String, String)>,
    /// What the prefix in a qualified name stands for.
    scope: Scope,
    /// What the sink borrows.
    _keep: Option<Box<dyn core::any::Any>>,
}

/// A generator as Python holds it.
pub(crate) struct Shared(RefCell<Generator>);

impl Shared {
    pub(crate) fn new(generator: Generator) -> Self {
        Self(RefCell::new(generator))
    }

    /// Refuses a call from the file's `write()`.
    pub(super) fn with(
        &self,
        f: impl FnOnce(&mut Generator) -> PyResult<()>,
    ) -> PyResult<()> {
        let msg = c"write() cannot use the generator that called it";
        let generator = self.0.try_borrow_mut();
        f(&mut *generator
            .map_err(|_| PyError::new(ExiPyErr::SaxError, msg))?)
    }
}

/// The URI, local name and value of an attribute.
type Attribute = [String; 3];

impl Generator {
    pub(crate) fn new(
        sink: impl EventSink + 'static,
        out: PyOutSink,
        keep: Option<Box<dyn core::any::Any>>,
    ) -> Self {
        let (sink, pending_ns) = (Box::new(sink), Vec::new());
        let scope = Scope::default();
        Self { sink, out, pending_ns, scope, _keep: keep }
    }

    /// Raises what `write()` raised, or a `SAXException` that says what
    /// libexi refused.
    pub(super) fn check(&self, result: exi::Result<()>) -> PyResult<()> {
        result.map_err(|e| match self.out.take_raised() {
            Some(raised) => raised,
            None => SAXException::error(&e),
        })
    }

    pub(super) fn start_prefix_mapping(
        &mut self,
        [prefix, uri]: &[ExiPyVal; 2],
    ) -> PyResult<()> {
        let prefix = prefix.opt_text(c"expected str prefix")?.unwrap_or("");
        let uri = uri.text(c"expected str uri")?;
        self.pending_ns.push((prefix.into(), uri.into()));
        Ok(())
    }

    /// Writes a start tag with the pending namespaces.
    fn start(&mut self, name: Name<'_>, attrs: &[Attribute]) -> PyResult<()> {
        let declared = core::mem::take(&mut self.pending_ns);
        let sink = &mut self.sink;
        let result = (|| {
            sink.start_element(name)?;
            for (prefix, uri) in &declared {
                sink.namespace(prefix, uri)?;
            }
            for [uri, local, value] in attrs {
                sink.attribute(Name::new(uri, local), value.as_str())?;
            }
            Ok(())
        })();
        self.check(result)
    }

    pub(super) fn start_element(
        &mut self,
        [name, attrs]: &[ExiPyVal; 2],
    ) -> PyResult<()> {
        let qname = name.text(c"expected str element name")?;
        let mut attrs = read_attrs(attrs)?;
        attrs.retain(|[uri, name, value]| {
            let prefix = match name.strip_prefix("xmlns") {
                Some("") => "",
                Some(rest) if rest.starts_with(':') => &rest[1..],
                _ => return true,
            };
            if uri.is_empty() {
                self.pending_ns.push((prefix.into(), value.clone()));
            }
            !uri.is_empty()
        });
        self.scope.push(self.pending_ns.clone());
        for [uri, name, _] in &mut attrs {
            // An attribute without a prefix is in no namespace.
            if uri.is_empty() && name.contains(':') {
                let (prefix, local) = split(name);
                *uri = uri_of(&self.scope, prefix)?.into();
                *name = local.into();
            }
        }
        let (prefix, local) = split(qname);
        let uri = String::from(uri_of(&self.scope, prefix)?);
        let name = Name::new(&uri, local);
        let name =
            if prefix.is_empty() { name } else { name.with_prefix(prefix) };
        self.start(name, &attrs)
    }

    pub(super) fn start_element_ns(
        &mut self,
        [name, qname, attrs]: &[ExiPyVal; 3],
    ) -> PyResult<()> {
        let Some((uri, local)) = tuple2_parts(name) else {
            let msg = c"expected (uri, localname) tuple";
            return Err(PyError::type_error(msg));
        };
        let (uri, local) = (uri.as_utf8(), local.as_utf8());
        let mut name = Name::new(uri.unwrap_or(""), local.unwrap_or(""));
        let qname = qname.as_utf8().and_then(|q| q.split_once(':'));
        if let Some((prefix, _)) = qname {
            name = name.with_prefix(prefix);
        }
        let mut attrs = read_attrs(attrs)?;
        attrs.retain(|[uri, ..]| uri != XMLNS);
        self.scope.push(self.pending_ns.clone());
        self.start(name, &attrs)
    }

    pub(super) fn end_element(&mut self) -> PyResult<()> {
        self.scope.pop();
        let result = self.sink.end_element();
        self.check(result)
    }

    pub(super) fn end_document(&mut self) -> PyResult<()> {
        let result = self.sink.end_document().and_then(|()| self.out.finish());
        self.check(result)
    }

    pub(super) fn characters(
        &mut self,
        [text]: &[ExiPyVal; 1],
    ) -> PyResult<()> {
        let result = self.sink.text(text.text(c"expected str content")?);
        self.check(result)
    }

    pub(super) fn processing_instruction(
        &mut self,
        [target, data]: &[ExiPyVal; 2],
    ) -> PyResult<()> {
        let target = target.text(c"expected str target")?;
        let data = data.text(c"expected str data")?;
        let result = self.sink.processing_instruction(target, data);
        self.check(result)
    }

    pub(super) fn comment(&mut self, [text]: &[ExiPyVal; 1]) -> PyResult<()> {
        let result = self.sink.comment(text.text(c"expected str comment")?);
        self.check(result)
    }
}

/// The prefix, empty if there is none, and the local name.
fn split(qname: &str) -> (&str, &str) {
    qname.split_once(':').unwrap_or(("", qname))
}

fn uri_of<'a>(scope: &'a Scope, prefix: &str) -> PyResult<&'a str> {
    let msg = c"a prefix is not declared";
    scope.uri(prefix).ok_or(PyError::new(ExiPyErr::SaxError, msg))
}

/// The URI, local name and value of each attribute in a `dict`,
/// `AttributesImpl` or `AttributesNSImpl`.
fn read_attrs(attrs: &ExiPyVal) -> PyResult<Vec<Attribute>> {
    let dict = if attrs.has_handle(&AttributesImpl::TYPE_DEF) {
        Some(unsafe { &*attrs.ptr.cast::<AttributesState>() }.attrs.clone())
    } else {
        HostRef::from_val(attrs)
    };
    let Some(dict) = dict else {
        return Err(PyError::type_error(c"expected dict"));
    };
    let text = |v: &ExiPyVal| String::from(v.as_utf8().unwrap_or(""));
    let mut out = Vec::new();
    dict_foreach(&dict, |name, value| {
        if let Some((uri, local)) = tuple2_parts(name) {
            out.push([text(&uri), text(&local), text(value)]);
        } else if name.as_utf8().is_some() {
            out.push([String::new(), text(name), text(value)]);
        }
        true
    })?;
    Ok(out)
}
