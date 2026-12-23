use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::CStr;

use crate::call::free;
use crate::dom::inner::DomNodeHandle;
use crate::ffi::{ExiPyPropDef, ExiPyTypeDef};
use crate::sax::host::HostRef;
use crate::value::{ExiPyVal, PyResult};

use super::Stylesheet::error;

static DOC: &CStr = cr#"What Stylesheet.transform() returns.

str() is the text that the stylesheet's xsl:output asks for:

>>> import exi.dom, exi.xslt
>>> hello = exi.xslt.Stylesheet('''
...     <xsl:stylesheet version="3.0"
...         xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
...       <xsl:output method="text"/>
...       <xsl:template match="/">Hello <xsl:value-of select="."/></xsl:template>
...     </xsl:stylesheet>''')
>>> str(hello.transform(exi.dom.parseString('<to>Ann</to>')))
'Hello Ann'
"#;

pub(super) struct State {
    /// A list, or what stopped the result from becoming one.
    pub(super) value: exege::Result<HostRef>,
    pub(super) document: Option<DomNodeHandle>,
    pub(super) text: exege::Result<String>,
    pub(super) secondary: HostRef,
    pub(super) messages: Vec<String>,
}

impl State {
    pub(super) fn into_object(self) -> ExiPyVal {
        ExiPyVal::object(self, &TYPE_DEF)
    }
}

fn text(r: &State) -> PyResult<&str> {
    r.text.as_deref().map_err(|e| error(e.clone()))
}

fn value(r: &State) -> PyResult<&HostRef> {
    r.value.as_ref().map_err(|e| error(e.clone()))
}

fn messages(r: &State) -> PyResult {
    let messages: Vec<ExiPyVal> =
        r.messages.iter().map(|m| m.as_str().into()).collect();
    crate::sax::host::list(&messages)
}

static PROPS: &[ExiPyPropDef] = props! {
    "document" => [|r: &State| r.document.as_ref().map(|d| d.wrap(d.node))],
        c"The result as a new Document. None if the stylesheet made something else, such as a map.";
    "value" => [value],
        c"The result as a list, as XPath.evaluate() returns it.";
    "secondary" => [|r: &State| r.secondary.clone()],
        c"A dict with a Result for each URI that xsl:result-document wrote to.";
    "messages" => [messages],
        c"A list of what xsl:message wrote, as str.";
};

/// Type descriptor for `exi.xslt.Result`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(refuse c"Stylesheet.transform() makes a Result"),
    free_fn: Some(free::<State>),
    str_fn: getter!(text),
    props: PROPS.as_ptr(),
    ..ExiPyTypeDef::new(c"Result", c"exi.xslt.Result", DOC)
};
