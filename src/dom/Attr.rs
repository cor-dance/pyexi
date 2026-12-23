use core::ffi::CStr;

use exi::dom::NodeKind;

use crate::ffi::{ExiPyPropDef, ExiPyTypeDef};
use crate::value::ExiPyVal;

use super::inner::{DomNodeHandle, qname_of};
use super::{Node, Text};

static DOC: &CStr = cr#"Attr()

Represents an attribute of an Element.

>>> import exi.dom
>>> doc = exi.dom.parseString('<item id="42"/>')
>>> attr = doc.documentElement.getAttributeNode('id')
>>> attr.name
'id'
>>> attr.value
'42'
>>> attr.ownerElement.tagName
'item'
>>> str(attr)
'<DOM Attr: id>'
"#;

fn owner_element(h: &DomNodeHandle) -> Option<ExiPyVal> {
    let parent = h.tree().parent(h.node)?;
    (h.tree().kind(parent) == NodeKind::Element).then(|| h.wrap(parent))
}

static NAME_PROP_DOC: &CStr = cr#"Qualified name of the attribute.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a xmlns:p="urn:p" p:x="1"/>')
>>> doc.documentElement.getAttributeNodeNS('urn:p', 'x').name
'p:x'
"#;

static VALUE_PROP_DOC: &CStr = cr#"String value of the attribute.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a x="1"/>')
>>> x = doc.documentElement.getAttributeNode('x')
>>> x.value
'1'
>>> x.value = '2'
>>> doc.toxml()
'<a x="2"/>'
"#;

static SPECIFIED_PROP_DOC: &CStr = cr#"True if this attribute was explicitly given a value.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a x="1"/>')
>>> doc.documentElement.getAttributeNode('x').specified
True
"#;

static OWNER_ELEMENT_PROP_DOC: &CStr = cr#"The Element node this attribute is attached to, or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a x="1"/>')
>>> x = doc.documentElement.getAttributeNode('x')
>>> x.ownerElement.tagName
'a'
>>> doc.createAttribute('y').ownerElement is None
True
"#;

static PROPS: &[ExiPyPropDef] = props! {
    "name" => [
        |h: &DomNodeHandle| qname_of(&h.tree(), h.node)
    ], NAME_PROP_DOC;
    "value" => [
        Text::data, |h, v| Node::set_content(h, v, c"Attr.value must be str")
    ], VALUE_PROP_DOC;
    "specified" => [|()| true],
        SPECIFIED_PROP_DOC;
    "ownerElement" => [owner_element],
        OWNER_ELEMENT_PROP_DOC;
};

/// Type descriptor for `exi.dom.Attr`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(
        refuse c"use Document.createAttribute() to create Attr nodes"
    ),
    props: PROPS.as_ptr(),
    ..Node::subtype(c"Attr", c"exi.dom.Attr", DOC)
};
