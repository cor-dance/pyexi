//! `exi.exi2`: a preview of EXI 2, whose format is still a draft. It
//! stays apart from the modules for EXI 1.0, which never read or write
//! it.

use alloc::vec::Vec;
use core::ffi::CStr;

use exi::exi2::{GrammarFile, StreamConfig};
use exi::grammar::GrammarSet;

use crate::codec::schema_arg;
use crate::ffi::{ExiPyMethodDef, ExiPyModuleDef, ExiPyTypePtr};
use crate::sax::host::{HostRef, map_list};
use crate::value::{ExiPyVal, ExiPyValTag, PyError, PyResult};

/// One file per Python class, named as it is.
macro_rules! classes {
    ($($name:ident)+) => {
        $(#[allow(non_snake_case)]
        pub mod $name;)+
    };
}

classes! {
    Exi2Error IncrementalParser StreamReader StreamWriter
}

static EXI2_DOC: &CStr =
    cr#"A preview of EXI 2: streams of grammars and documents.

The format is a draft. It will change, and a later version of this module may
not read what this one writes. Use it to try EXI 2, not to store data.

One stream holds many documents. Its writer sends each grammar once, or names
it by its SHA-256, and documents then use it by number. Number 0 is no schema.

>>> import io, exi.dom, exi.exi2
>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...     <xs:element name="n" type="xs:int"/></xs:schema>'''
>>> out = io.BytesIO()
>>> writer = exi.exi2.StreamWriter(out)
>>> number = writer.grammar(xsd)
>>> for text in '<n>7</n>', '<n>8</n>':
...     writer.write(exi.dom.parseString(text), grammar=number, strict=True)

The reader needs no schema, because the stream has it:

>>> reader = exi.exi2.StreamReader()
>>> reader.feed(out.getvalue())
>>> [document.toxml() for document in iter(reader.read, None)]
['<n>7</n>', '<n>8</n>']
"#;

static COMPILE_SCHEMA_DOC: &CStr = cr#"compile_schema(schema)

Return the bytes of the .exig file for a schema, which is XSD text or already
such a file. Streams send these bytes, or name them by their SHA-256.

>>> import exi.exi2, hashlib
>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...     <xs:element name="n" type="xs:int"/></xs:schema>'''
>>> file = exi.exi2.compile_schema(xsd)
>>> exi.exi2.compile_schema(file) == file
True
>>> len(hashlib.sha256(file).digest())
32
"#;

/// The `.exig` file for a schema, compiled if it is XSD.
fn grammar_file(schema: &ExiPyVal) -> PyResult<GrammarFile> {
    let msg = c"schema must be str (XSD) or bytes (XSD or .exig)";
    let schema = schema_arg(schema)?.ok_or(PyError::type_error(msg))?;
    let file = match schema.trim_ascii_start().starts_with(b"<") {
        true => GrammarSet::from_xsd(schema)
            .and_then(|set| GrammarFile::new(&set.to_exig()?)),
        false => GrammarFile::new(schema),
    };
    file.map_err(Exi2Error::error)
}

/// Reads the `known` and `skip_missing` arguments of the readers.
fn stream_config(
    [known, skip_missing]: &[ExiPyVal; 2],
) -> PyResult<StreamConfig> {
    let skip_missing = skip_missing.flag(c"skip_missing must be bool")?;
    let mut config = StreamConfig::new().skip_missing(skip_missing);
    let Some(known) = known.given() else { return Ok(config) };
    let list = match known.tag {
        ExiPyValTag::PyObj => HostRef::from_val(known),
        _ => None,
    };
    let msg = c"known must be a list or tuple of schemas";
    let list = list.ok_or(PyError::type_error(msg))?;
    for file in map_list(&list, grammar_file)? {
        config = config.known(file);
    }
    Ok(config)
}

fn compile_schema((): (), [schema]: &[ExiPyVal; 1]) -> PyResult {
    let file = grammar_file(schema)?;
    Ok(ExiPyVal::bytes(Vec::from(file.octets())))
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "compile_schema"(1) => compile_schema, COMPILE_SCHEMA_DOC;
};

static TYPES: &[ExiPyTypePtr] = &[
    ExiPyTypePtr(&Exi2Error::TYPE_DEF),
    ExiPyTypePtr(&StreamWriter::TYPE_DEF),
    ExiPyTypePtr(&StreamReader::TYPE_DEF),
    ExiPyTypePtr(&IncrementalParser::TYPE_DEF),
    ExiPyTypePtr::NULL,
];

/// Descriptor for the `exi.exi2` submodule.
pub static MODULE: ExiPyModuleDef = ExiPyModuleDef {
    methods: METHODS.as_ptr(),
    types: TYPES.as_ptr(),
    ..ExiPyModuleDef::new(c"exi2", c"exi.exi2", EXI2_DOC)
};
