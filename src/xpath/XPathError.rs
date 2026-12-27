use core::ffi::CStr;

use crate::ffi::ExiPyTypeDef;
use crate::query::exception;

static DOC: &CStr = c"XPathError(msg='', code=None)

An error in an expression, or while it is evaluated. Its code is the one that
the W3C specifications give, such as 'XPST0003' for a syntax error.

>>> import exi.xpath
>>> try:
...     exi.xpath.evaluate('1 div 0')
... except exi.xpath.XPathError as e:
...     print(e.code)
FOAR0001
>>> exi.xpath.XPathError(msg='bad', code='XPST0003').code
'XPST0003'

XQueryError and XSLTError are subclasses.
";

/// Type descriptor for `exi.xpath.XPathError`.
pub static TYPE_DEF: ExiPyTypeDef =
    exception(c"XPathError", c"exi.xpath.XPathError", DOC);
