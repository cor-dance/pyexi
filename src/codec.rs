//! What the DOM and SAX share to read and write EXI.
//!
//! | Argument | Meaning |
//! |---|---|
//! | `schema` | XSD text when it starts with `<`, otherwise `.exig` |
//! | `strict` | Refuse what the schema does not allow |
//! | `coding` | One of [`CODINGS`] |
//! | `preserve` | Names from [`PRESERVE`]: what EXI drops by default |

use alloc::boxed::Box;
use alloc::string::String;
use core::ffi::CStr;

use exi::grammar::{GrammarSet, Grammars};
use exi::header::{Sniff, sniff};
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::{
    Coding, ErrorKind, Event, EventSink, EventSource, Options, Position,
    Preserve, Reader, Status, Value,
};

use crate::sax::host::{HostRef, list_foreach};
use crate::value::{ExiPyVal, ExiPyValTag, PyError, PyResult};

const CODINGS: &[(&str, Coding)] = &[
    ("bit-packed", Coding::BitPacked),
    ("byte-aligned", Coding::ByteAligned),
    ("pre-compression", Coding::PreCompression),
    ("compression", Coding::Compression),
];

const PRESERVE: &[(&str, Preserve)] = &[
    ("comments", Preserve::COMMENTS),
    ("pis", Preserve::PIS),
    ("dtd", Preserve::DTD),
    ("prefixes", Preserve::PREFIXES),
    ("lexical", Preserve::LEXICAL_VALUES),
];

/// True for EXI. No text in UTF-8 or UTF-16 looks like it.
pub fn is_exi(bytes: &[u8]) -> bool {
    matches!(sniff(bytes), Sniff::Exi { .. })
}

/// The bytes of a `schema` argument.
pub fn schema_arg(schema: &ExiPyVal) -> PyResult<Option<&[u8]>> {
    let msg = c"schema must be str (XSD), bytes (XSD or .exig) or None";
    schema
        .given()
        .map(|s| s.as_bytes().ok_or(PyError::type_error(msg)))
        .transpose()
}

pub fn load_grammar_set(schema: Option<&[u8]>) -> exi::Result<GrammarSet> {
    match schema {
        None => Ok(GrammarSet::schemaless()),
        Some(xsd) if xsd.trim_ascii_start().starts_with(b"<") => {
            GrammarSet::from_xsd(xsd)
        }
        Some(exig) => GrammarSet::from_exig(exig),
    }
}

/// Reads a `coding` argument into an EXI [`Coding`].
pub fn coding_arg(coding: &ExiPyVal) -> PyResult<Coding> {
    let Some(coding) = coding.given() else { return Ok(Coding::BitPacked) };
    // Underscores too, as this accepted before.
    let name = coding.text(c"coding must be str")?.replace('_', "-");
    find(CODINGS, &name).ok_or(PyError::value_error(
        c"coding must be 'bit-packed', 'byte-aligned', 'pre-compression' or 'compression'",
    ))
}

/// Reads the `strict`, `coding` and `preserve` arguments.
pub fn options_args(args: [&ExiPyVal; 3]) -> PyResult<Options> {
    Ok(build_options(args)??)
}

/// As [`options_args`], for a caller with an exception of its own.
pub fn build_options(
    [strict, coding, preserve]: [&ExiPyVal; 3],
) -> PyResult<exi::Result<Options>> {
    let strict = strict.flag(c"strict must be bool")?;
    let coding = coding_arg(coding)?;
    let options = Options::builder()
        .coding(coding)
        .strict(strict)
        .preserve(preserve_arg(preserve)?);
    Ok(options.build())
}

fn preserve_arg(names: &ExiPyVal) -> PyResult<Preserve> {
    let mut out = Preserve::empty();
    let Some(names) = names.given() else { return Ok(out) };
    let msg: &CStr = c"preserve must be a list or tuple of 'comments', 'pis', 'dtd', 'prefixes' and 'lexical'";
    let list = match names.tag {
        ExiPyValTag::PyObj => HostRef::from_val(names),
        _ => None,
    }
    .ok_or(PyError::type_error(msg))?;
    let mut known = true;
    list_foreach(&list, |name| {
        match name.as_utf8().and_then(|name| find(PRESERVE, name)) {
            Some(flag) => out |= flag,
            None => known = false,
        }
        known
    })?;
    if known { Ok(out) } else { Err(PyError::value_error(msg)) }
}

fn find<T: Copy>(table: &[(&str, T)], name: &str) -> Option<T> {
    table.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

/// Runs a reader to the end of `bytes`. A reader takes at most what
/// its buffer holds, so one `feed` is not enough. `step` drains the
/// reader into its sink.
pub fn pump<R: EventSource>(
    reader: &mut R,
    mut bytes: &[u8],
    feed: impl Fn(&mut R, &[u8]) -> usize,
    end_input: impl Fn(&mut R),
    mut step: impl FnMut(&mut R) -> exi::Result<Status>,
) -> exi::Result<()> {
    loop {
        let n = feed(reader, bytes);
        bytes = &bytes[n..];
        if bytes.is_empty() {
            end_input(reader);
        }
        if step(reader)? == Status::End {
            return Ok(());
        }
    }
}

/// A sink that knows when its document has ended.
struct Ended<'a, S> {
    sink: &'a mut S,
    ended: bool,
}

impl<S: EventSink> EventSink for Ended<'_, S> {
    fn event(&mut self, event: &Event<'_>) -> exi::Result<()> {
        self.ended = matches!(event, Event::EndDocument);
        self.sink.event(event)
    }
}

/// Reads one EXI document, and refuses input after it.
pub fn read_one(
    reader: &mut Reader<'_>,
    bytes: &[u8],
    sink: &mut impl EventSink,
) -> exi::Result<()> {
    let mut sink = Ended { sink, ended: false };
    pump(reader, bytes, Reader::feed, Reader::end_input, |r| {
        match r.drain(&mut sink)? {
            // More input than the document has.
            Status::NeedInput if sink.ended => Err(leftover(end_of(r))),
            status => Ok(status),
        }
    })?;
    match end_of(reader) {
        end if end < bytes.len() as u64 => Err(leftover(end)),
        _ => Ok(()),
    }
}

/// How many bytes an EXI document takes. Call this right after its last
/// event, because the reader then drops what follows. The bits that
/// fill the last byte belong to the document.
pub fn end_of<const N: usize>(reader: &Reader<'_, N>) -> u64 {
    let at = reader.position();
    at.byte + u64::from(at.bit > 0)
}

/// Input after the end of an EXI document, at `byte`. To drop it, as
/// the reader does, would lose a second message without a word.
pub fn leftover(byte: u64) -> exi::Error {
    let msg = "input after the end of the document";
    let at = Position { byte, ..Position::default() };
    exi::Error::new(ErrorKind::Grammar, msg).at(at)
}

/// The lexical form of a value.
pub fn lexical(value: &Value<'_>) -> exi::Result<String> {
    if let Value::Str(s) = value {
        return Ok((*s).into());
    }
    let mut buf = alloc::vec![0; 64];
    loop {
        match value.write_lexical(&mut buf) {
            Ok(text) => return Ok(text.into()),
            Err(e) if e.kind() == ErrorKind::BufferFull => {
                buf = alloc::vec![0; buf.len() * 4];
            }
            Err(e) => return Err(e),
        }
    }
}

/// Grammars with the string pool they borrow.
pub struct OwnGrammars {
    // Dropped in this order.
    grammars: *mut Grammars<'static>,
    set: *mut GrammarSet,
    strings: *mut GlobalStrings,
}

impl OwnGrammars {
    pub fn new(schema: Option<&[u8]>) -> exi::Result<Self> {
        let set = load_grammar_set(schema)?;
        let strings = GlobalStrings::new(GlobalConfig::new())?;
        let mut own = Self {
            grammars: core::ptr::null_mut(),
            set: Box::into_raw(Box::new(set)),
            strings: Box::into_raw(Box::new(strings)),
        };
        // SAFETY: both live until `own` drops, on an error too.
        let grammars = unsafe { (*own.set).attach(&*own.strings)? };
        own.grammars = Box::into_raw(Box::new(grammars));
        Ok(own)
    }

    /// # Safety
    ///
    /// The reference must not outlive `self`.
    pub unsafe fn get(&self) -> &'static Grammars<'static> {
        unsafe { &*self.grammars }
    }
}

impl Drop for OwnGrammars {
    fn drop(&mut self) {
        unsafe {
            if !self.grammars.is_null() {
                drop(Box::from_raw(self.grammars));
            }
            drop(Box::from_raw(self.set));
            drop(Box::from_raw(self.strings));
        }
    }
}
