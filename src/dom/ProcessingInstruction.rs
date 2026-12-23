use core::ffi::CStr;

use crate::ffi::{ExiPyPropDef, ExiPyTypeDef};
use crate::value::{ExiPyVal, PyResult};

use super::inner::DomNodeHandle;
use super::{Node, Text};

static DOC: &CStr = cr#"ProcessingInstruction()

Represents an XML processing instruction (PI).

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> pi = doc.createProcessingInstruction('xml-stylesheet', 'href="a.css"')
>>> pi.target
'xml-stylesheet'
>>> pi.data
'href="a.css"'
>>> str(pi)
'<DOM PI: xml-stylesheet>'
"#;

fn set_target(h: &DomNodeHandle, target: &ExiPyVal) -> PyResult<()> {
    h.tree_mut().rename(h.node, target.text(c"target must be str")?)?;
    Ok(())
}

static TARGET_PROP_DOC: &CStr = c"Target of the processing instruction.

>>> import exi.dom
>>> pi = exi.dom.Document().createProcessingInstruction('go', 'now')
>>> pi.target
'go'
>>> pi.target = 'stop'
>>> pi.toxml()
'<?stop now?>'
";

static DATA_PROP_DOC: &CStr = c"Data of the processing instruction.

>>> import exi.dom
>>> pi = exi.dom.Document().createProcessingInstruction('go', 'now')
>>> pi.data
'now'
>>> pi.data = 'later'
>>> pi.toxml()
'<?go later?>'
";

static PROPS: &[ExiPyPropDef] = props! {
    "target" => [Node::own_name, set_target],
        TARGET_PROP_DOC;
    "data" => [Text::data, Text::set_data],
        DATA_PROP_DOC;
};

/// Type descriptor for `exi.dom.ProcessingInstruction`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(
        refuse c"use Document.createProcessingInstruction() to create ProcessingInstruction nodes"
    ),
    props: PROPS.as_ptr(),
    ..Node::subtype(
        c"ProcessingInstruction",
        c"exi.dom.ProcessingInstruction",
        DOC,
    )
};
