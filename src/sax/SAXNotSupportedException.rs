use core::ffi::CStr;

use crate::ffi::ExiPyTypeDef;

use super::SAXException;

static DOC: &CStr = c"SAXNotSupportedException(msg, exception=None)

Exception class for an unsupported operation.

>>> import exi.sax
>>> e = exi.sax.SAXNotSupportedException('not supported')
>>> isinstance(e, exi.sax.SAXException)
True
>>> e.getMessage()
'not supported'

exception is as for SAXException:

>>> cause = ValueError('cause')
>>> exi.sax.SAXNotSupportedException('msg', exception=cause).getException() is cause
True
";

/// Type descriptor for `exi.sax.SAXNotSupportedException`.
pub static TYPE_DEF: ExiPyTypeDef = SAXException::subclass(
    c"SAXNotSupportedException",
    c"exi.sax.SAXNotSupportedException",
    DOC,
);
