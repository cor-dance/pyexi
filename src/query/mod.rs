//! What `exi.xpath`, `exi.xquery` and `exi.xslt` share.
//!
//! [`input`] turns Python arguments into XDM values, and [`output`]
//! turns results into Python objects.
//!
//! | XDM | Python |
//! |---|---|
//! | node of a document the caller gave | the same node, live |
//! | node the query built | a node of a new `Document` |
//! | namespace node | `(prefix, uri)` |
//! | `xs:boolean` | `bool` |
//! | `xs:integer` | `int` |
//! | `xs:decimal` | `decimal.Decimal` |
//! | `xs:float`, `xs:double` | `float` |
//! | `xs:hexBinary`, `xs:base64Binary` | `bytes` |
//! | `xs:QName` | `(uri, localname)`, as in SAX |
//! | any other atomic value | `str` |
//! | sequence | `list` |
//! | array | `list` inside the `list` |
//! | map | `dict` |
//! | JNode | its value |
//!
//! No Python code runs while a query does: it could change a tree that
//! the query is reading.

pub mod input;
pub mod output;

use alloc::format;
use alloc::string::String;
use core::ffi::{CStr, c_void};

use exege::xpath::StaticContext;
use exi::OwnedName;

use crate::ffi::ExiPyTypeDef;
use crate::sax::host::{
    HostRef, dict_foreach, message, new_exception, raise_obj, set_attr,
};
use crate::value::{ExiPyVal, PyError, PyResult};

/// How deep calls of functions and templates may nest. The 64 that
/// `exege` allows by default are meant for a thread's own stack.
pub const MAX_CALLS: usize = 256;

/// How deep the parts of an expression may nest, as in the `exege`
/// command. The whole expression counts as one level.
pub const MAX_EXPR_NESTING: usize = 2_000;

/// The stack for one query. `MAX_CALLS` and `MAX_EXPR_NESTING` need
/// more than a thread's 8 MB. Pages are only used as they are touched.
const STACK: usize =
    if cfg!(target_pointer_width = "64") { 256 << 20 } else { 64 << 20 };

/// Compiles or runs a query with room to recurse.
///
/// `f` must not call Python, which measures how much of the thread's
/// own stack is left. A panic passes through to `guard`.
pub fn with_stack<R>(f: impl FnOnce() -> R) -> R {
    stacker::grow(STACK, f)
}

/// Raises `type_def` with the message and code of `e`.
pub fn raise(
    type_def: &'static ExiPyTypeDef,
    e: impl Into<exege::Error>,
) -> PyError {
    let e = e.into();
    let code = e.name().unwrap_or(e.code().as_str());
    let args = [format!("{e}").into(), code.into()];
    match new_exception(type_def, &args) {
        Ok(exc) => match HostRef::from_val(&exc) {
            Some(exc) => raise_obj(exc.as_ptr()),
            None => PyError::runtime(c"query error"),
        },
        Err(e) => e,
    }
}

fn init(exc: *mut c_void, [msg, code]: &[ExiPyVal; 2]) -> PyResult {
    let msg = msg.set().copied().unwrap_or(ExiPyVal::static_str(""));
    set_attr(exc, c"_msg", &msg)?;
    set_attr(exc, c"code", code.given().unwrap_or(&ExiPyVal::NONE))
}

/// An exception with a message and a `code`.
pub const fn exception(
    name: &'static CStr,
    full_name: &'static CStr,
    doc: &'static CStr,
) -> ExiPyTypeDef {
    ExiPyTypeDef {
        str_fn: getter!(message),
        is_exception: true,
        init_fn: Some(method!("XPathError"["msg", "code"] => init)),
        new_kw_names: keywords!("msg", "code"),
        ..ExiPyTypeDef::new(name, full_name, doc)
    }
}

/// Calls `f` with each name and value of a `dict` argument. The value
/// is the caller's, so it lives as long as `arg`.
pub fn each_name(
    arg: &ExiPyVal,
    msg: &'static CStr,
    mut f: impl FnMut(&str, &ExiPyVal) -> PyResult<()>,
) -> PyResult<()> {
    let Some(arg) = arg.given() else { return Ok(()) };
    let dict = HostRef::from_val(arg).ok_or(PyError::type_error(msg))?;
    let mut out = Ok(());
    dict_foreach(&dict, |name, value| {
        out = match name.as_utf8() {
            Some(name) => f(name, value),
            None if name.given().is_none() => f("", value),
            None => Err(PyError::type_error(msg)),
        };
        out.is_ok()
    })?;
    out
}

/// A name given as `local` or `{uri}local`.
pub fn name(text: &str) -> PyResult<OwnedName> {
    OwnedName::parse_clark(text).map_err(|_| {
        PyError::value_error(c"a name must be 'local' or '{uri}local'")
    })
}

/// The static context for `namespaces`, `base_uri`, and
/// `static_typing`.
pub fn static_context(
    namespaces: &ExiPyVal,
    base_uri: &ExiPyVal,
    static_typing: &ExiPyVal,
) -> PyResult<StaticContext> {
    let mut statics = StaticContext::new();
    statics.set_max_nesting(MAX_EXPR_NESTING);
    let msg = c"namespaces must be a dict of prefixes and URIs";
    each_name(namespaces, msg, |prefix, uri| {
        let uri = uri.text(msg)?;
        match prefix {
            "" => statics.set_default_element_namespace(uri),
            prefix => statics.bind_namespace(prefix, uri),
        }
        Ok(())
    })?;
    statics.set_base_uri(base_uri.opt_text(c"base_uri must be str")?);
    if static_typing.flag(c"static_typing must be bool")? {
        statics = statics.with_static_typing(true);
    }
    Ok(statics)
}

/// `<XPath '//a'>`, for the `repr()` of a compiled expression.
pub fn describe(kind: &str, source: &str) -> String {
    format!("<{kind} {source:?}>")
}
