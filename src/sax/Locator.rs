use alloc::rc::Rc;
use alloc::string::String;
use core::cell::Cell;
use core::ffi::CStr;

use crate::call::free;
use crate::ffi::{ExiPyMethodDef, ExiPyTypeDef};
use crate::value::ExiPyVal;

static DOC: &CStr = c"Locator()

Interface for associating a SAX event with a document location.

>>> import exi.sax
>>> loc = exi.sax.Locator()
>>> loc.getLineNumber()
-1
>>> loc.getColumnNumber()
-1
";

static GET_COL_DOC: &CStr = c"getColumnNumber()

Return the column number where the current event ends.

>>> import exi.sax
>>> exi.sax.Locator().getColumnNumber()
-1
";

static GET_LINE_DOC: &CStr = c"getLineNumber()

Return the line number where the current event ends.

>>> import exi.sax
>>> exi.sax.Locator().getLineNumber()
-1
";

static GET_PUBLIC_DOC: &CStr = c"getPublicId()

Return the public identifier for the current event.

>>> import exi.sax
>>> exi.sax.Locator().getPublicId() is None
True
";

static GET_SYSTEM_DOC: &CStr = c"getSystemId()

Return the system identifier for the current event.

>>> import exi.sax
>>> exi.sax.Locator().getSystemId() is None
True
";

/// The line and column of a place in the input. Each is -1 if there are
/// none, as in EXI.
pub type Place = (isize, isize);

pub struct LocatorState {
    /// The parser moves this on with each event.
    pub at: Rc<Cell<Place>>,
    pub public_id: Option<String>,
    pub system_id: Option<String>,
}

impl LocatorState {
    pub fn into_object(self) -> ExiPyVal {
        ExiPyVal::object(self, &TYPE_DEF)
    }
}

fn new(_: &[ExiPyVal; 0]) -> ExiPyVal {
    let at = Rc::new(Cell::new((-1, -1)));
    LocatorState { at, public_id: None, system_id: None }.into_object()
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "getColumnNumber"(0) => |l: &LocatorState, _| l.at.get().1, GET_COL_DOC;
    "getLineNumber"(0) => |l: &LocatorState, _| l.at.get().0, GET_LINE_DOC;
    "getPublicId"(0) => |l: &LocatorState, _| l.public_id.clone(), GET_PUBLIC_DOC;
    "getSystemId"(0) => |l: &LocatorState, _| l.system_id.clone(), GET_SYSTEM_DOC;
};

/// Type descriptor for `exi.sax.Locator`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!("Locator"(0) => new),
    free_fn: Some(free::<LocatorState>),
    methods: METHODS.as_ptr(),
    ..ExiPyTypeDef::new(c"Locator", c"exi.sax.Locator", DOC)
};
