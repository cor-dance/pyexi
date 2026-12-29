use core::ffi::CStr;

use crate::call::free;
use crate::ffi::ExiPyTypeDef;
use crate::sax;
use crate::sax::XMLReader::XMLReaderState;
use crate::value::{ExiPyVal, PyResult};

use super::stream_config;

static DOC: &CStr = c"IncrementalParser(known=(), skip_missing=False)

An exi.sax.IncrementalParser for EXI 2. It keeps no document in memory and
calls startDocument() and endDocument() for each one in the stream.

>>> import io, exi.exi2, exi.sax
>>> out = io.BytesIO()
>>> writer = exi.exi2.StreamWriter(out)
>>> for text in '<a>one</a>', '<a>two</a>':
...     exi.sax.parseString(text, writer.generator(streamed=True))
>>> class Handler(exi.sax.ContentHandler):
...     def characters(self, content):
...         print(content)
...     def endDocument(self):
...         print('end')
>>> parser = exi.exi2.IncrementalParser()
>>> parser.setContentHandler(Handler())
>>> parser.feed(out.getvalue())
one
end
two
end
>>> parser.close()

known and skip_missing are those of StreamReader:

>>> parser = exi.exi2.IncrementalParser(known=[], skip_missing=True)
";

fn new(args: &[ExiPyVal; 2]) -> PyResult {
    let mut state = XMLReaderState::default();
    state.exi2 = Some(stream_config(args)?);
    Ok(ExiPyVal::object(state, &TYPE_DEF))
}

/// Type descriptor for `exi.exi2.IncrementalParser`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!("IncrementalParser"["known", "skip_missing"] => new),
    new_kw_names: keywords!("known", "skip_missing"),
    free_fn: Some(free::<XMLReaderState>),
    base_type: &sax::IncrementalParser::TYPE_DEF,
    ..ExiPyTypeDef::new(
        c"IncrementalParser",
        c"exi.exi2.IncrementalParser",
        DOC,
    )
};
