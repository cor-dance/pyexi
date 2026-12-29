use core::ffi::{CStr, c_void};

use crate::dom::inner::dom_err;
use crate::ffi::ExiPyTypeDef;
use crate::sax::host::{message, set_attr};
use crate::value::{ExiPyVal, PyError, PyResult};

static DOC: &CStr = c"Exi2Error(msg)

Raised by what is in exi.exi2 when it cannot write or compile something.

>>> import exi.exi2
>>> try:
...     exi.exi2.compile_schema('<not-a-schema/>')
... except exi.exi2.Exi2Error as e:
...     print('not a schema')
not a schema
>>> str(exi.exi2.Exi2Error('bad stream'))
'bad stream'
";

fn init(exc: *mut c_void, [msg]: &[ExiPyVal; 1]) -> PyResult {
    let msg = msg.set().copied().unwrap_or(ExiPyVal::static_str(""));
    set_attr(exc, c"_msg", &msg)
}

/// Raises an `Exi2Error` with the message from `e`.
pub(super) fn error(e: exi::Error) -> PyError {
    dom_err(&TYPE_DEF, &alloc::format!("{e}"))
}

/// Type descriptor for `exi.exi2.Exi2Error`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    str_fn: getter!(message),
    is_exception: true,
    init_fn: Some(method!("Exi2Error"["msg"] => init)),
    new_kw_names: keywords!("msg"),
    ..ExiPyTypeDef::new(c"Exi2Error", c"exi.exi2.Exi2Error", DOC)
};
