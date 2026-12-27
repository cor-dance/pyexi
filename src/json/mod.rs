use alloc::string::String;
use core::ffi::CStr;

use exi::{Header, Options, SchemaId};

use crate::codec::coding_arg;
use crate::ffi::{
    ExiPyConstDef, ExiPyMethodDef, ExiPyModuleDef, ExiPyTypePtr,
};
use crate::value::{ExiPyVal, PyError, PyResult};

#[allow(non_snake_case)]
pub mod JSONError;

static JSON_DOC: &CStr = cr#"W3C EXI for JSON (EXI4JSON) encoding and decoding.

>>> import exi.json
>>> packet = exi.json.to_exi('{"a":1,"b":[true,null]}')
>>> exi.json.from_exi(packet)
'{"a":1,"b":[true,null]}'

Numbers keep every digit. Key names that are empty, reserved, contain ``_``,
or are not valid XML NCNames are escaped per EXI4JSON section 3.1.1.
"#;

static TO_EXI_DOC: &CStr =
    cr#"to_exi(json, coding='bit-packed', header_options=False)

Encode JSON text (str or UTF-8 bytes) as EXI4JSON bytes.

coding is 'bit-packed', 'byte-aligned', 'pre-compression' or 'compression'.
When header_options is True, the stream header includes the EXI options
document so from_exi() can decode it without specifying coding.

>>> import exi.json
>>> data = exi.json.to_exi('{"k":42}', coding='byte-aligned', header_options=True)
>>> exi.json.from_exi(data)
'{"k":42}'
"#;

static FROM_EXI_DOC: &CStr = cr#"from_exi(data, coding=None)

Decode EXI4JSON bytes to JSON text.

If the stream header carries options, they are used (and schemaId must be
'exi4json'). For a bare header, coding selects the coding ('bit-packed' when
omitted).

>>> import exi.json
>>> exi.json.from_exi(exi.json.to_exi('[1,2,3]'))
'[1,2,3]'
"#;

static ESCAPE_KEY_DOC: &CStr = cr#"escape_key(key)

Escape a JSON object key name as an XML NCName per EXI4JSON section 3.1.1.

>>> import exi.json
>>> exi.json.escape_key('a number')
'a_32.number'
>>> exi.json.escape_key('map')
'_.map'
"#;

static UNESCAPE_KEY_DOC: &CStr = cr#"unescape_key(name)

Unescape an EXI4JSON element local name back to its JSON object key.

>>> import exi.json
>>> exi.json.unescape_key('a_32.number')
'a number'
>>> exi.json.unescape_key('_.map')
'map'
"#;

fn json_options(coding: &ExiPyVal) -> PyResult<Options> {
    let coding = coding_arg(coding)?;
    Options::builder()
        .coding(coding)
        .strict(true)
        .schema_id(SchemaId::Id(exi::json::SCHEMA_ID.into()))
        .build()
        .map_err(JSONError::error)
}

fn to_exi(
    (): (),
    [json, coding, header_options]: &[ExiPyVal; 3],
) -> PyResult {
    let Some(json) = json.set() else {
        return Err(PyError::type_error(
            c"to_exi() missing required argument: 'json'",
        ));
    };
    let bytes = json
        .as_bytes()
        .ok_or(PyError::type_error(c"json must be str or bytes"))?;
    let text = core::str::from_utf8(bytes)
        .map_err(|_| PyError::value_error(c"json bytes must be UTF-8"))?;
    let opts = json_options(coding)?;
    let with_opts = header_options.flag(c"header_options must be bool")?;
    let header = match with_opts {
        true => Header::WithOptions { cookie: false },
        false => Header::Bare { cookie: false },
    };
    let out =
        exi::json::to_exi_with(text, opts, header).map_err(JSONError::error)?;
    Ok(ExiPyVal::bytes(out))
}

fn from_exi((): (), [data, coding]: &[ExiPyVal; 2]) -> PyResult<String> {
    let Some(data) = data.set() else {
        return Err(PyError::type_error(
            c"from_exi() missing required argument: 'data'",
        ));
    };
    let bytes = match data.tag {
        crate::value::ExiPyValTag::Bytes => data.as_bytes().unwrap_or(&[]),
        _ => return Err(PyError::type_error(c"data must be bytes")),
    };
    match coding.given() {
        None => exi::json::from_exi(bytes).map_err(JSONError::error),
        Some(_) => {
            let opts = json_options(coding)?;
            exi::json::from_exi_with(bytes, Some(opts))
                .map_err(JSONError::error)
        }
    }
}

fn escape_key((): (), [key]: &[ExiPyVal; 1]) -> PyResult<String> {
    let key = key.text(c"key must be str")?;
    Ok(exi::json::escape_key(key).into_owned())
}

fn unescape_key((): (), [name]: &[ExiPyVal; 1]) -> PyResult<String> {
    let name = name.text(c"name must be str")?;
    exi::json::unescape_key(name)
        .map(|s| s.into_owned())
        .map_err(JSONError::error)
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "to_exi"["json", "coding", "header_options"] => to_exi, TO_EXI_DOC;
    "from_exi"["data", "coding"] => from_exi, FROM_EXI_DOC;
    "escape_key"(1) => escape_key, ESCAPE_KEY_DOC;
    "unescape_key"(1) => unescape_key, UNESCAPE_KEY_DOC;
};

static TYPES: &[ExiPyTypePtr] = &[
    ExiPyTypePtr(&JSONError::TYPE_DEF),
    ExiPyTypePtr::NULL,
];

static CONSTANTS: &[ExiPyConstDef] = &[
    ExiPyConstDef::new(c"NS", ExiPyVal::static_str(exi::json::NS)),
    ExiPyConstDef::new(
        c"SCHEMA_ID",
        ExiPyVal::static_str(exi::json::SCHEMA_ID),
    ),
    ExiPyConstDef::SENTINEL,
];

/// Descriptor for the `exi.json` submodule.
pub static MODULE: ExiPyModuleDef = ExiPyModuleDef {
    methods: METHODS.as_ptr(),
    types: TYPES.as_ptr(),
    constants: CONSTANTS.as_ptr(),
    ..ExiPyModuleDef::new(c"json", c"exi.json", JSON_DOC)
};
