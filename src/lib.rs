//! The `exi` Python package. `python/cpython.c` builds it from the
//! tables that [`MODULE`] points to.

extern crate alloc;

#[macro_use]
mod tables;
mod call;
mod codec;
mod dom;
mod exi2;
mod ffi;
mod json;
mod query;
mod sax;
mod value;
mod xpath;
mod xquery;
mod xslt;

use core::ffi::{CStr, c_char};

use call::cstr;
use ffi::{ExiPyModuleDef, ExiPyModulePtr};

static VERSION: &CStr = cstr(concat!(env!("CARGO_PKG_VERSION"), "\0"));

static DOC: &CStr =
    c"XML, JSON and EXI: SAX, DOM, JSON, XPath, XQuery and XSLT.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b>1</b><b>2</b></a>')
>>> packet = doc.toexi()
>>> len(packet) < len(doc.toxml())
True

What reads XML reads EXI too:

>>> import exi.sax, exi.xpath
>>> exi.xpath.evaluate('sum(/a/b)', exi.dom.parseString(packet))
[3.0]
";
static CREDITS: &CStr =
    c"Copyright (C) 2010-2026 Arc Riley. Licensed under PSF-2.0.";

/// Returns a null-terminated pointer to the static exi version string.
#[unsafe(no_mangle)]
pub extern "C" fn exi_py_version() -> *const c_char {
    VERSION.as_ptr()
}

/// Returns a null-terminated pointer to the static exi package
/// docstring.
#[unsafe(no_mangle)]
pub extern "C" fn exi_py_doc() -> *const c_char {
    DOC.as_ptr()
}

/// Returns a null-terminated pointer to the static exi credits string.
#[unsafe(no_mangle)]
pub extern "C" fn exi_py_credits() -> *const c_char {
    CREDITS.as_ptr()
}

static SUBMODULES: &[ExiPyModulePtr] = &[
    ExiPyModulePtr(&sax::MODULE),
    ExiPyModulePtr(&dom::MODULE),
    ExiPyModulePtr(&json::MODULE),
    ExiPyModulePtr(&xpath::MODULE),
    ExiPyModulePtr(&xquery::MODULE),
    ExiPyModulePtr(&xslt::MODULE),
    // After `sax`, for the base of its parser.
    ExiPyModulePtr(&exi2::MODULE),
    ExiPyModulePtr::NULL,
];

/// Root `exi` module descriptor.
pub static MODULE: ExiPyModuleDef = ExiPyModuleDef {
    submodules: SUBMODULES.as_ptr(),
    ..ExiPyModuleDef::new(c"exi", c"exi", DOC)
};

/// Returns the root `exi` module descriptor.
#[unsafe(no_mangle)]
pub extern "C" fn exi_py_root_module() -> *const ExiPyModuleDef {
    &MODULE
}
