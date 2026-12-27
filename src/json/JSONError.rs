use core::ffi::{CStr, c_void};

use crate::dom::inner::dom_err;
use crate::ffi::ExiPyTypeDef;
use crate::sax::host::{message, set_attr};
use crate::value::{ExiPyVal, PyError, PyResult};

static DOC: &CStr = cr#"JSONError(msg)

Raised when EXI for JSON encoding, decoding, or key unescaping fails.

>>> import exi.json
>>> try:
...     exi.json.to_exi('{"a":')
... except exi.json.JSONError as e:
...     print('not JSON')
not JSON
>>> str(exi.json.JSONError('bad JSON'))
'bad JSON'
"#;

fn init(exc: *mut c_void, [msg]: &[ExiPyVal; 1]) -> PyResult {
    let msg = msg.set().copied().unwrap_or(ExiPyVal::static_str(""));
    set_attr(exc, c"_msg", &msg)
}

/// Raises a `JSONError` with the message from `e`.
pub(super) fn error(e: exi::Error) -> PyError {
    dom_err(&TYPE_DEF, &alloc::format!("{e}"))
}

/// Type descriptor for `exi.json.JSONError`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    str_fn: getter!(message),
    is_exception: true,
    init_fn: Some(method!("JSONError"["msg"] => init)),
    new_kw_names: keywords!("msg"),
    ..ExiPyTypeDef::new(c"JSONError", c"exi.json.JSONError", DOC)
};
