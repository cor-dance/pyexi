use core::ffi::CStr;

use crate::ffi::ExiPyTypeDef;
use crate::query::exception;
use crate::xpath::XPathError;

static DOC: &CStr = cr#"XQueryError(msg='', code=None)

An error in a query, or while it is evaluated.

>>> import exi.xquery
>>> try:
...     exi.xquery.evaluate('error(QName("urn:app", "late"), "too late")')
... except exi.xquery.XQueryError as e:
...     print(e.code)
Q{urn:app}late
>>> exi.xquery.XQueryError(msg='bad', code='XPST0003').code
'XPST0003'
"#;

/// Type descriptor for `exi.xquery.XQueryError`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    base_type: &XPathError::TYPE_DEF,
    ..exception(c"XQueryError", c"exi.xquery.XQueryError", DOC)
};
