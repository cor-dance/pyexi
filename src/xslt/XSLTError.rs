use core::ffi::CStr;

use crate::ffi::ExiPyTypeDef;
use crate::query::exception;
use crate::xpath::XPathError;

static DOC: &CStr = c"XSLTError(msg='', code=None)

An error in a stylesheet, or while it runs.

>>> import exi.xslt
>>> try:
...     exi.xslt.Stylesheet('<not-xslt/>')
... except exi.xslt.XSLTError as e:
...     print(e.code)
XTSE0150
";

/// Type descriptor for `exi.xslt.XSLTError`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    base_type: &XPathError::TYPE_DEF,
    ..exception(c"XSLTError", c"exi.xslt.XSLTError", DOC)
};
