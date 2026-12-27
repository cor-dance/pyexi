use core::ffi::CStr;

use crate::ffi::ExiPyTypeDef;

use super::{SAXException, SAXNotSupportedException};

static DOC: &CStr = c"SAXReaderNotAvailable(msg, exception=None)

Exception class for a missing parser driver.

>>> import exi.sax
>>> e = exi.sax.SAXReaderNotAvailable('no parser')
>>> isinstance(e, exi.sax.SAXNotSupportedException)
True
>>> e.getMessage()
'no parser'

exception is as for SAXException:

>>> cause = ValueError('cause')
>>> exi.sax.SAXReaderNotAvailable('msg', exception=cause).getException() is cause
True
";

/// Type descriptor for `exi.sax.SAXReaderNotAvailable`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    base_type: &SAXNotSupportedException::TYPE_DEF,
    ..SAXException::subclass(
        c"SAXReaderNotAvailable",
        c"exi.sax.SAXReaderNotAvailable",
        DOC,
    )
};
