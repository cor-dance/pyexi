use core::ffi::CStr;

use super::{Node, Text};
use crate::ffi::{ExiPyPropDef, ExiPyTypeDef};

static DOC: &CStr = cr#"Comment()

Represents an XML comment node.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> c = doc.createComment(' note ')
>>> c.data
' note '
>>> c.toxml()
'<!-- note -->'
>>> str(c)
'<DOM Comment node " note ">'
"#;

static DATA_PROP_DOC: &CStr = c"Text content of the comment.

>>> import exi.dom
>>> comment = exi.dom.Document().createComment('one')
>>> comment.data
'one'
>>> comment.data = 'two'
>>> comment.toxml()
'<!--two-->'
";

static LENGTH_PROP_DOC: &CStr = c"Number of characters in the comment.

>>> import exi.dom
>>> exi.dom.Document().createComment('one').length
3
";

static PROPS: &[ExiPyPropDef] = props! {
    "data" => [Text::data, Text::set_data], DATA_PROP_DOC;
    "length" => [Text::length], LENGTH_PROP_DOC;
};

/// Type descriptor for `exi.dom.Comment`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(
        refuse c"use Document.createComment() to create Comment nodes"
    ),
    props: PROPS.as_ptr(),
    ..Node::subtype(c"Comment", c"exi.dom.Comment", DOC)
};
