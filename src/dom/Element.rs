use alloc::vec::Vec;
use core::ffi::CStr;

use exi::dom::{Document as ExiDocument, NodeId, NodeKind};

use crate::ffi::{ExiPyMethodDef, ExiPyPropDef, ExiPyTypeDef};
use crate::value::{ExiPyVal, PyResult};

use super::inner::{DomNodeHandle, dom_err, make_exi_name, qname_of};
use super::{Attr, DOMException, Node, NodeList};

static DOC: &CStr = cr#"Element()

Represents an element in a DOM Document.

>>> import exi.dom
>>> doc = exi.dom.parseString('<item id="1"><name>Widget</name></item>')
>>> el = doc.documentElement
>>> el.tagName
'item'
>>> el.getAttribute('id')
'1'
>>> el.getElementsByTagName('name')[0].firstChild.data
'Widget'
>>> str(el)
'<DOM Element: item>'
"#;

static GET_ATTR_DOC: &CStr = cr#"getAttribute(name)

Return the value of attribute 'name' as a string, or '' if absent.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a x="1"/>')
>>> doc.documentElement.getAttribute('x')
'1'
>>> doc.documentElement.getAttribute('missing')
''
"#;

static SET_ATTR_DOC: &CStr = cr#"setAttribute(name, value)

Add a new attribute or update an existing attribute's value.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a/>')
>>> doc.documentElement.setAttribute('k', 'v')
>>> doc.toxml()
'<a k="v"/>'
"#;

static REMOVE_ATTR_DOC: &CStr = cr#"removeAttribute(name)

Remove the attribute with qualified name 'name'.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a k="v"/>')
>>> doc.documentElement.removeAttribute('k')
>>> doc.documentElement.hasAttribute('k')
False
"#;

static HAS_ATTR_DOC: &CStr = cr#"hasAttribute(name)

Return True if this element has an attribute named 'name'.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a k="v"/>')
>>> doc.documentElement.hasAttribute('k')
True
"#;

static GET_ATTR_NS_DOC: &CStr = cr#"getAttributeNS(namespaceURI, localName)

Return the value of the attribute with (namespaceURI, localName), or ''.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a xmlns:p="urn:x" p:k="v"/>')
>>> doc.documentElement.getAttributeNS('urn:x', 'k')
'v'
"#;

static SET_ATTR_NS_DOC: &CStr =
    c"setAttributeNS(namespaceURI, qualifiedName, value)

Add or update a namespace-qualified attribute.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a/>')
>>> doc.documentElement.setAttributeNS('urn:x', 'p:k', 'v')
>>> doc.documentElement.getAttributeNS('urn:x', 'k')
'v'
";

static REMOVE_ATTR_NS_DOC: &CStr =
    cr#"removeAttributeNS(namespaceURI, localName)

Remove the attribute with (namespaceURI, localName).

>>> import exi.dom
>>> doc = exi.dom.parseString('<a xmlns:p="urn:x" p:k="v"/>')
>>> doc.documentElement.removeAttributeNS('urn:x', 'k')
>>> doc.documentElement.hasAttributeNS('urn:x', 'k')
False
"#;

static HAS_ATTR_NS_DOC: &CStr = cr#"hasAttributeNS(namespaceURI, localName)

Return True if this element has an attribute with (namespaceURI, localName).

>>> import exi.dom
>>> doc = exi.dom.parseString('<a xmlns:p="urn:x" p:k="v"/>')
>>> doc.documentElement.hasAttributeNS('urn:x', 'k')
True
"#;

static GET_ATTR_NODE_DOC: &CStr = cr#"getAttributeNode(name)

Return the Attr node for attribute 'name', or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a x="1"/>')
>>> doc.documentElement.getAttributeNode('x').value
'1'
"#;

static SET_ATTR_NODE_DOC: &CStr = c"setAttributeNode(newAttr)

Attach an Attr node to this element. Return the one it replaces, or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a x=\"0\"/>')
>>> attr = doc.createAttribute('x')
>>> attr.value = '1'
>>> doc.documentElement.setAttributeNode(attr).value
'0'
>>> doc.documentElement.getAttribute('x')
'1'
";

static REMOVE_ATTR_NODE_DOC: &CStr = cr#"removeAttributeNode(oldAttr)

Detach and return oldAttr from this element.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a x="1"/>')
>>> attr = doc.documentElement.getAttributeNode('x')
>>> removed = doc.documentElement.removeAttributeNode(attr)
>>> removed.value
'1'
"#;

static GET_ATTR_NODE_NS_DOC: &CStr =
    cr#"getAttributeNodeNS(namespaceURI, localName)

Return the Attr node for (namespaceURI, localName), or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a xmlns:p="urn:x" p:k="v"/>')
>>> doc.documentElement.getAttributeNodeNS('urn:x', 'k').value
'v'
"#;

static GET_ELEMS_DOC: &CStr = c"getElementsByTagName(name)

Return a NodeList of all descendant elements with tag name 'name' (or '*').

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b><c/></b><b/></a>')
>>> len(doc.documentElement.getElementsByTagName('b'))
2
";

static GET_ELEMS_NS_DOC: &CStr = cr#"getElementsByTagNameNS(namespaceURI, localName)

Return a NodeList of all descendant elements matching (namespaceURI, localName).

>>> import exi.dom
>>> doc = exi.dom.parseString('<a xmlns:p="urn:x"><p:b/><b/></a>')
>>> len(doc.documentElement.getElementsByTagNameNS('urn:x', 'b'))
1
"#;

static SET_ID_DOC: &CStr = cr#"setIdAttribute(name)

Mark attribute 'name' as an ID attribute, for Document.getElementById().

>>> import exi.dom
>>> doc = exi.dom.parseString('<a key="x1"/>')
>>> doc.getElementById('x1') is None
True
>>> doc.documentElement.setIdAttribute('key')
>>> doc.getElementById('x1').tagName
'a'
"#;

static SET_ID_NS_DOC: &CStr = cr#"setIdAttributeNS(namespaceURI, localName)

Mark attribute (namespaceURI, localName) as an ID attribute, for
Document.getElementById().

>>> import exi.dom
>>> doc = exi.dom.parseString('<a xmlns:p="urn:x" p:key="x1"/>')
>>> doc.documentElement.setIdAttributeNS('urn:x', 'key')
>>> doc.getElementById('x1').tagName
'a'
"#;

const NAME: &CStr = c"expected str name";
const VALUE: &CStr = c"expected str value";

/// Marks an attribute as an ID for `getElementById()`.
fn set_id(h: &DomNodeHandle, attr: PyResult<Option<NodeId>>) -> PyResult<()> {
    let Some(attr) = attr? else {
        let missing = &DOMException::NotFoundErr::TYPE_DEF;
        return Err(dom_err(missing, "attribute not found"));
    };
    h.doc.borrow_mut().ids.insert(attr);
    Ok(())
}

/// The attribute named by a `(name,)` argument.
pub(super) fn named(
    h: &DomNodeHandle,
    [name]: &[ExiPyVal; 1],
) -> PyResult<Option<NodeId>> {
    let name = name.text(NAME)?;
    let doc = h.tree();
    Ok(doc.attributes(h.node).find(|&a| qname_of(&doc, a) == name))
}

/// Reads `(namespaceURI, localName)` arguments.
fn expanded_name([uri, local]: &[ExiPyVal; 2]) -> PyResult<(&str, &str)> {
    let uri = uri.opt_text(c"expected str or None for uri")?;
    Ok((uri.unwrap_or(""), local.text(c"expected str localName")?))
}

/// The attribute named by `(namespaceURI, localName)` arguments.
pub(super) fn named_ns(
    h: &DomNodeHandle,
    args: &[ExiPyVal; 2],
) -> PyResult<Option<NodeId>> {
    Ok(h.tree().attribute_node(h.node, expanded_name(args)?))
}

fn get_attribute(
    h: &DomNodeHandle,
    args: &[ExiPyVal; 1],
) -> PyResult<ExiPyVal> {
    let value = named(h, args)?.map(|a| h.tree().content(a));
    Ok(value.unwrap_or_default().into())
}

fn set_attribute(
    h: &DomNodeHandle,
    [name, value]: &[ExiPyVal; 2],
) -> PyResult<()> {
    let (name, value) = (name.text(NAME)?, value.text(VALUE)?);
    h.tree_mut().set_attribute(h.node, name, value)?;
    Ok(())
}

/// Unlinks an attribute, if there is one. A Python `Attr` may still
/// hold it, so it is not freed.
fn remove(h: &DomNodeHandle, attr: PyResult<Option<NodeId>>) -> PyResult<()> {
    if let Some(attr) = attr? {
        h.tree_mut().unlink(attr);
    }
    Ok(())
}

fn get_attribute_ns(
    h: &DomNodeHandle,
    args: &[ExiPyVal; 2],
) -> PyResult<ExiPyVal> {
    let value = h.tree().attribute(h.node, expanded_name(args)?);
    Ok(value.unwrap_or_default().into())
}

fn set_attribute_ns(
    h: &DomNodeHandle,
    [uri, qname, value]: &[ExiPyVal; 3],
) -> PyResult<()> {
    let uri = uri.opt_text(c"expected str or None for uri")?;
    let qname = qname.text(c"expected str qualifiedName")?;
    let value = value.text(VALUE)?;
    h.tree_mut().set_attribute(h.node, make_exi_name(uri, qname), value)?;
    Ok(())
}

pub(super) fn get_attribute_node(
    h: &DomNodeHandle,
    args: &[ExiPyVal; 1],
) -> PyResult<Option<ExiPyVal>> {
    Ok(named(h, args)?.map(|a| h.wrap(a)))
}

pub(super) fn get_attribute_node_ns(
    h: &DomNodeHandle,
    args: &[ExiPyVal; 2],
) -> PyResult<Option<ExiPyVal>> {
    Ok(named_ns(h, args)?.map(|a| h.wrap(a)))
}

fn attr_arg(attr: &ExiPyVal) -> PyResult<&DomNodeHandle> {
    DomNodeHandle::arg(attr, &Attr::TYPE_DEF, c"expected Attr node")
}

pub(super) fn set_attribute_node(
    h: &DomNodeHandle,
    [attr]: &[ExiPyVal; 1],
) -> PyResult<Option<ExiPyVal>> {
    let attr = attr_arg(attr)?;
    h.check_same_doc(attr, "wrong document")?;
    let attr = attr.node;
    let owner = h.tree().parent(attr);
    if owner == Some(h.node) {
        return Ok(None);
    }
    if owner.is_some() {
        let in_use = &DOMException::InuseAttributeErr::TYPE_DEF;
        return Err(dom_err(in_use, "the attribute is on another element"));
    }
    let old = {
        let doc = h.tree();
        doc.name(attr).and_then(|name| doc.attribute_node(h.node, name))
    };
    // `attach_attribute` would free it, and Python may hold it.
    if let Some(old) = old {
        h.tree_mut().unlink(old);
    }
    let attached = h.tree_mut().attach_attribute(h.node, attr);
    if let (Err(_), Some(old)) = (&attached, old) {
        let _ = h.tree_mut().attach_attribute(h.node, old);
    }
    attached?;
    Ok(old.map(|old| h.wrap(old)))
}

fn remove_attribute_node(
    h: &DomNodeHandle,
    [arg]: &[ExiPyVal; 1],
) -> PyResult {
    let attr = attr_arg(arg)?;
    if h.tree().parent(attr.node) != Some(h.node) {
        let missing = &DOMException::NotFoundErr::TYPE_DEF;
        return Err(dom_err(missing, "attr not on element"));
    }
    h.tree_mut().unlink(attr.node);
    Ok(*arg)
}

/// The elements below `h` that `matches`, in document order.
fn descendants(
    h: &DomNodeHandle,
    matches: impl Fn(&ExiDocument<'static>, NodeId) -> bool,
) -> ExiPyVal {
    fn walk(
        doc: &ExiDocument<'static>,
        root: NodeId,
        matches: &dyn Fn(&ExiDocument<'static>, NodeId) -> bool,
        out: &mut Vec<NodeId>,
    ) {
        for k in doc.children(root) {
            if doc.kind(k) == NodeKind::Element {
                if matches(doc, k) {
                    out.push(k);
                }
                walk(doc, k, matches, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(&h.tree(), h.node, &matches, &mut out);
    NodeList::make_node_list(h, out)
}

pub(super) fn get_elements_by_tag_name(
    h: &DomNodeHandle,
    [name]: &[ExiPyVal; 1],
) -> PyResult {
    let name = name.text(NAME)?;
    Ok(descendants(h, |doc, k| name == "*" || qname_of(doc, k) == name))
}

pub(super) fn get_elements_by_tag_name_ns(
    h: &DomNodeHandle,
    args: &[ExiPyVal; 2],
) -> PyResult {
    let (uri, local) = expanded_name(args)?;
    Ok(descendants(h, |doc, k| {
        doc.name(k).is_some_and(|n| {
            (uri == "*" || n.uri() == uri)
                && (local == "*" || n.local_name() == local)
        })
    }))
}

static SET_ATTR_NODE_NS_DOC: &CStr = c"setAttributeNodeNS(attr)

Add or replace an attribute, matched by namespace and local name. Return the
one it replaces, or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a/>')
>>> root = doc.documentElement
>>> x = doc.createAttributeNS('urn:p', 'p:x')
>>> x.value = '1'
>>> root.setAttributeNodeNS(x) is None
True
>>> root.getAttributeNS('urn:p', 'x')
'1'
";

static METHODS: &[ExiPyMethodDef] = methods! {
    "getAttribute"(1) => get_attribute, GET_ATTR_DOC;
    "setAttribute"(2) => set_attribute, SET_ATTR_DOC;
    "removeAttribute"(1) => |h, args| remove(h, named(h, args)), REMOVE_ATTR_DOC;
    "hasAttribute"(1) => |h: &DomNodeHandle, args| PyResult::Ok(
        named(h, args)?.is_some()
    ), HAS_ATTR_DOC;
    "getAttributeNS"(2) => get_attribute_ns, GET_ATTR_NS_DOC;
    "setAttributeNS"(3) => set_attribute_ns, SET_ATTR_NS_DOC;
    "removeAttributeNS"(2) => |h, args| remove(h, named_ns(h, args)), REMOVE_ATTR_NS_DOC;
    "hasAttributeNS"(2) => |h: &DomNodeHandle, args| PyResult::Ok(
        named_ns(h, args)?.is_some()
    ), HAS_ATTR_NS_DOC;
    "getAttributeNode"(1) => get_attribute_node, GET_ATTR_NODE_DOC;
    "setAttributeNode"(1) => set_attribute_node, SET_ATTR_NODE_DOC;
    "removeAttributeNode"(1) => remove_attribute_node, REMOVE_ATTR_NODE_DOC;
    "getAttributeNodeNS"(2) => get_attribute_node_ns, GET_ATTR_NODE_NS_DOC;
    "setAttributeNodeNS"(1) => set_attribute_node, SET_ATTR_NODE_NS_DOC;
    "getElementsByTagName"(1) => get_elements_by_tag_name, GET_ELEMS_DOC;
    "getElementsByTagNameNS"(2) => get_elements_by_tag_name_ns, GET_ELEMS_NS_DOC;
    "setIdAttribute"(1) => |h, args| set_id(h, named(h, args)), SET_ID_DOC;
    "setIdAttributeNS"(2) => |h, args| set_id(h, named_ns(h, args)), SET_ID_NS_DOC;
};

static TAG_NAME_PROP_DOC: &CStr = cr#"Qualified tag name of the element.

>>> import exi.dom
>>> doc = exi.dom.parseString('<p:a xmlns:p="urn:p"/>')
>>> doc.documentElement.tagName
'p:a'
"#;

static PROPS: &[ExiPyPropDef] = props! {
    "tagName" => [
        |h: &DomNodeHandle| qname_of(&h.tree(), h.node)
    ], TAG_NAME_PROP_DOC;
};

/// Type descriptor for `exi.dom.Element`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(
        refuse c"use Document.createElement() to create Element nodes"
    ),
    methods: METHODS.as_ptr(),
    props: PROPS.as_ptr(),
    ..Node::subtype(c"Element", c"exi.dom.Element", DOC)
};
