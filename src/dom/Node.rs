use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use core::ffi::CStr;
use core::hash::{Hash, Hasher};
use std::hash::DefaultHasher;

use exi::dom::{Document as ExiDocument, NodeId, NodeKind};

use crate::call::free;
use crate::ffi::{ExiPyMethodDef, ExiPyPropDef, ExiPyTypeDef};
use crate::value::{ExiPyVal, PyResult};

use super::NamedNodeMap::make_named_node_map;
use super::NodeList::make_node_list;
use super::children::{
    append_child, clone_node, insert_before, normalize, remove_child,
    replace_child,
};
use super::inner::{DomNodeHandle, qname_of};
use super::serialize::{toprettyxml, toxml};

pub const ELEMENT_NODE: isize = 1;
pub const ATTRIBUTE_NODE: isize = 2;
pub const TEXT_NODE: isize = 3;
pub const CDATA_SECTION_NODE: isize = 4;
pub const ENTITY_REFERENCE_NODE: isize = 5;
pub const ENTITY_NODE: isize = 6;
pub const PROCESSING_INSTRUCTION_NODE: isize = 7;
pub const COMMENT_NODE: isize = 8;
pub const DOCUMENT_NODE: isize = 9;
pub const DOCUMENT_TYPE_NODE: isize = 10;
pub const DOCUMENT_FRAGMENT_NODE: isize = 11;
pub const NOTATION_NODE: isize = 12;

static DOC: &CStr = c"Node()

Base class for all DOM nodes.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a>hello</a>')
>>> root = doc.documentElement
>>> root.nodeType == exi.dom.ELEMENT_NODE
True
>>> root.firstChild.nodeValue
'hello'
>>> str(root)
'<DOM Element: a>'

Two objects for the same node are equal, so nodes work in sets and as dict
keys. Nodes with the same content are not equal:

>>> root == doc.documentElement
True
>>> root == exi.dom.parseString('<a>hello</a>').documentElement
False
";

static HAS_CHILD_DOC: &CStr = c"hasChildNodes()

Return True if this node has any children.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b/></a>')
>>> doc.documentElement.hasChildNodes()
True
";

static HAS_ATTRS_DOC: &CStr = cr#"hasAttributes()

Return True if this node has any attributes.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a x="1"/>')
>>> doc.documentElement.hasAttributes()
True
"#;

static APPEND_DOC: &CStr = c"appendChild(newChild)

Add newChild to the end of the list of children of this node.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> root = doc.createElement('root')
>>> _ = doc.appendChild(root)
>>> _ = root.appendChild(doc.createElement('item'))
>>> doc.toxml()
'<root><item/></root>'
";

static INSERT_BEFORE_DOC: &CStr = c"insertBefore(newChild, refChild)

Insert newChild before existing child refChild (or append if refChild is None).

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><c/></a>')
>>> root = doc.documentElement
>>> _ = root.insertBefore(doc.createElement('b'), root.firstChild)
>>> doc.toxml()
'<a><b/><c/></a>'
>>> _ = root.insertBefore(doc.createElement('d'), None)
>>> doc.toxml()
'<a><b/><c/><d/></a>'
";

static REMOVE_CHILD_DOC: &CStr = c"removeChild(oldChild)

Remove oldChild from the list of children and return it.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b/></a>')
>>> removed = doc.documentElement.removeChild(doc.documentElement.firstChild)
>>> removed.tagName
'b'
";

static REPLACE_CHILD_DOC: &CStr = c"replaceChild(newChild, oldChild)

Replace oldChild with newChild and return oldChild.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b/></a>')
>>> root = doc.documentElement
>>> _ = root.replaceChild(doc.createElement('c'), root.firstChild)
>>> doc.toxml()
'<a><c/></a>'
";

static CLONE_DOC: &CStr = c"cloneNode(deep=False)

Return a duplicate of this node (deeply if deep=True).

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b>hi</b></a>')
>>> c = doc.documentElement.cloneNode(True)
>>> c.toxml()
'<a><b>hi</b></a>'
";

static NORMALIZE_DOC: &CStr = c"normalize()

Merge adjacent Text nodes under this node.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> r = doc.createElement('r')
>>> _ = r.appendChild(doc.createTextNode('a'))
>>> _ = r.appendChild(doc.createTextNode('b'))
>>> r.normalize()
>>> len(r.childNodes)
1
>>> r.firstChild.data
'ab'
";

static IS_SAME_DOC: &CStr = c"isSameNode(other)

Return True if other refers to the same underlying DOM node.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a/>')
>>> doc.documentElement.isSameNode(doc.firstChild)
True
";

static TOXML_DOC: &CStr = cr#"toxml(encoding=None)

Serialize this node and its descendants to XML.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a x="1">hi</a>')
>>> doc.documentElement.toxml()
'<a x="1">hi</a>'

With an encoding, return bytes that declare it:

>>> doc = exi.dom.parseString('<a>\xe9\u20ac</a>')
>>> doc.toxml('iso-8859-1')
b'<?xml version="1.0" encoding="iso-8859-1" ?><a>\xe9&#8364;</a>'
"#;

static TOPRETTYXML_DOC: &CStr =
    cr#"toprettyxml(indent='\t', newl='\n', encoding=None)

Serialize this node to pretty-printed XML.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b/></a>')
>>> print(doc.toprettyxml(indent='  '), end='')
<?xml version="1.0" ?>
<a>
  <b/>
</a>
>>> doc.toprettyxml(indent='', newl='|', encoding='utf-8')
b'<?xml version="1.0" encoding="utf-8" ?>|<a>|<b/>|</a>|'
"#;

static UNLINK_DOC: &CStr = c"unlink()

Unlink this node from its parent.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b/></a>')
>>> b = doc.documentElement.firstChild
>>> b.unlink()
>>> doc.toxml()
'<a/>'
";

/// What every node type shares; each adds its own constructor, methods
/// and properties.
pub const fn subtype(
    name: &'static CStr,
    full_name: &'static CStr,
    doc: &'static CStr,
) -> ExiPyTypeDef {
    ExiPyTypeDef {
        free_fn: Some(free::<DomNodeHandle>),
        str_fn: getter!(describe),
        eq_fn: lookup!(is_same),
        hash_fn: length!(hash),
        base_type: &TYPE_DEF,
        ..ExiPyTypeDef::new(name, full_name, doc)
    }
}

/// `str(node)`.
fn describe(h: &DomNodeHandle) -> String {
    if h.is_fragment(h.node) {
        return "<DOM DocumentFragment>".into();
    }
    let d = h.tree();
    let name = d.node_name(h.node);
    match d.kind(h.node) {
        NodeKind::Document => "<DOM Document>".into(),
        NodeKind::Element => {
            format!("<DOM Element: {}>", qname_of(&d, h.node))
        }
        NodeKind::Attribute => format!("<DOM Attr: {}>", qname_of(&d, h.node)),
        NodeKind::Text => format!("<DOM Text node {:?}>", d.content(h.node)),
        NodeKind::Comment => {
            format!("<DOM Comment node {:?}>", d.content(h.node))
        }
        NodeKind::ProcessingInstruction => format!("<DOM PI: {name}>"),
        NodeKind::Doctype => format!("<DOM DocumentType: {name}>"),
        NodeKind::EntityReference => format!("<DOM EntityRef: {name}>"),
    }
}

fn has_attributes(h: &DomNodeHandle, _: &[ExiPyVal; 0]) -> bool {
    h.kind() == NodeKind::Element
        && h.tree().attributes(h.node).next().is_some()
}

/// Reads a `Node` argument that belongs in the document of `h`.
pub(super) fn node_arg<'a>(
    arg: &'a ExiPyVal,
    msg: &'static CStr,
) -> PyResult<&'a DomNodeHandle> {
    DomNodeHandle::arg(arg, &TYPE_DEF, msg)
}

fn is_same_node(h: &DomNodeHandle, [other]: &[ExiPyVal; 1]) -> bool {
    is_same(h, other)
}

/// `node == other`. Python objects for a node come and go, so they are
/// equal when the node is the same.
fn is_same(h: &DomNodeHandle, other: &ExiPyVal) -> bool {
    node_arg(other, c"").is_ok_and(|other| {
        Rc::ptr_eq(&h.doc, &other.doc) && h.node == other.node
    })
}

/// `hash(node)`, which fits [`is_same`] and outlives any change to the
/// node.
fn hash(h: &DomNodeHandle) -> isize {
    let mut hasher = DefaultHasher::new();
    (Rc::as_ptr(&h.doc).addr(), h.node).hash(&mut hasher);
    hasher.finish() as isize
}

/// The target of a processing instruction or the name of a doctype.
pub(super) fn own_name(h: &DomNodeHandle) -> String {
    h.tree().node_name(h.node).into()
}

fn node_type(h: &DomNodeHandle) -> isize {
    match h.kind() {
        _ if h.is_fragment(h.node) => DOCUMENT_FRAGMENT_NODE,
        NodeKind::Element => ELEMENT_NODE,
        NodeKind::Attribute => ATTRIBUTE_NODE,
        NodeKind::Text => TEXT_NODE,
        NodeKind::ProcessingInstruction => PROCESSING_INSTRUCTION_NODE,
        NodeKind::Comment => COMMENT_NODE,
        NodeKind::Document => DOCUMENT_NODE,
        NodeKind::Doctype => DOCUMENT_TYPE_NODE,
        NodeKind::EntityReference => ENTITY_REFERENCE_NODE,
    }
}

fn node_name(h: &DomNodeHandle) -> String {
    let d = h.tree();
    match d.kind(h.node) {
        _ if h.is_fragment(h.node) => "#document-fragment".into(),
        NodeKind::Document => "#document".into(),
        NodeKind::Text => "#text".into(),
        NodeKind::Comment => "#comment".into(),
        NodeKind::Element | NodeKind::Attribute => qname_of(&d, h.node),
        _ => d.node_name(h.node).into(),
    }
}

fn node_value(h: &DomNodeHandle) -> Option<String> {
    let d = h.tree();
    matches!(
        d.kind(h.node),
        NodeKind::Text
            | NodeKind::Comment
            | NodeKind::ProcessingInstruction
            | NodeKind::Attribute
    )
    .then(|| d.content(h.node))
}

/// Sets the text of a node, or returns `TypeError(msg)`.
pub(super) fn set_content(
    h: &DomNodeHandle,
    val: &ExiPyVal,
    msg: &'static CStr,
) -> PyResult<()> {
    h.tree_mut().set_content(h.node, val.text(msg)?)?;
    Ok(())
}

/// A property that is another node, or `None`.
pub(super) fn linked(
    h: &DomNodeHandle,
    link: impl Fn(&ExiDocument<'static>, NodeId) -> Option<NodeId>,
) -> Option<ExiPyVal> {
    link(&h.tree(), h.node).map(|node| h.wrap(node))
}

fn child_nodes(h: &DomNodeHandle) -> ExiPyVal {
    let kids = h.tree().children(h.node).collect();
    make_node_list(h, kids)
}

fn attributes(h: &DomNodeHandle) -> Option<ExiPyVal> {
    (h.kind() == NodeKind::Element && !h.is_fragment(h.node))
        .then(|| make_named_node_map(h))
}

/// A property that is part of the name of the node.
fn name_part(
    h: &DomNodeHandle,
    part: impl for<'a> Fn(exi::Name<'a>) -> Option<&'a str>,
) -> Option<String> {
    if h.is_fragment(h.node) {
        return None;
    }
    let doc = h.tree();
    doc.name(h.node).and_then(part).map(String::from)
}

fn filled(s: Option<&str>) -> Option<&str> {
    s.filter(|s| !s.is_empty())
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "hasChildNodes"(0) => |h: &DomNodeHandle, _| {
        h.tree().first_child(h.node).is_some()
    }, HAS_CHILD_DOC;
    "hasAttributes"(0) => has_attributes, HAS_ATTRS_DOC;
    "appendChild"(1) => append_child, APPEND_DOC;
    "insertBefore"(2) => insert_before, INSERT_BEFORE_DOC;
    "removeChild"(1) => remove_child, REMOVE_CHILD_DOC;
    "replaceChild"(2) => replace_child, REPLACE_CHILD_DOC;
    "cloneNode"["deep"] => clone_node, CLONE_DOC;
    "normalize"(0) => |h: &DomNodeHandle, _| {
        normalize(&mut h.tree_mut(), h.node)
    }, NORMALIZE_DOC;
    "isSameNode"(1) => is_same_node, IS_SAME_DOC;
    "toxml"["encoding"] => toxml, TOXML_DOC;
    "toprettyxml"["indent", "newl", "encoding"] => toprettyxml, TOPRETTYXML_DOC;
    "unlink"(0) => |h: &DomNodeHandle, _| {
        h.tree_mut().unlink(h.node)
    }, UNLINK_DOC;
};

static NODE_TYPE_PROP_DOC: &CStr = c"Integer constant identifying the type of this node.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a/>')
>>> doc.nodeType == exi.dom.DOCUMENT_NODE
True
>>> doc.documentElement.nodeType == exi.dom.ELEMENT_NODE
True
";

static NODE_NAME_PROP_DOC: &CStr = c"Name of this node, depending on its type.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a>text</a>')
>>> doc.nodeName
'#document'
>>> doc.documentElement.nodeName
'a'
>>> doc.documentElement.firstChild.nodeName
'#text'
";

static NODE_VALUE_PROP_DOC: &CStr = c"Value of this node, depending on its type.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a>one</a>')
>>> doc.documentElement.nodeValue is None
True
>>> text = doc.documentElement.firstChild
>>> text.nodeValue
'one'
>>> text.nodeValue = 'two'
>>> doc.toxml()
'<a>two</a>'
";

static PARENT_NODE_PROP_DOC: &CStr = c"Parent of this node, or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b/></a>')
>>> b = doc.documentElement.firstChild
>>> b.parentNode.tagName
'a'
>>> doc.parentNode is None
True
";

static CHILD_NODES_PROP_DOC: &CStr = c"NodeList of all children of this node.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b/><c/></a>')
>>> [child.tagName for child in doc.documentElement.childNodes]
['b', 'c']
";

static FIRST_CHILD_PROP_DOC: &CStr = c"First child of this node, or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b/><c/></a>')
>>> b = doc.documentElement.firstChild
>>> b.tagName
'b'
>>> b.firstChild is None
True
";

static LAST_CHILD_PROP_DOC: &CStr = c"Last child of this node, or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b/><c/></a>')
>>> c = doc.documentElement.lastChild
>>> c.tagName
'c'
>>> c.lastChild is None
True
";

static PREVIOUS_SIBLING_PROP_DOC: &CStr = c"Node immediately preceding this node, or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b/><c/></a>')
>>> c = doc.documentElement.lastChild
>>> c.previousSibling.tagName
'b'
>>> c.previousSibling.previousSibling is None
True
";

static NEXT_SIBLING_PROP_DOC: &CStr = c"Node immediately following this node, or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b/><c/></a>')
>>> b = doc.documentElement.firstChild
>>> b.nextSibling.tagName
'c'
>>> b.nextSibling.nextSibling is None
True
";

static ATTRIBUTES_PROP_DOC: &CStr = cr#"NamedNodeMap of attributes for Element nodes, else None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a x="1">text</a>')
>>> doc.documentElement.attributes['x'].value
'1'
>>> doc.documentElement.firstChild.attributes is None
True
"#;

static OWNER_DOCUMENT_PROP_DOC: &CStr = c"The Document object associated with this node.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a/>')
>>> doc.documentElement.ownerDocument.isSameNode(doc)
True
>>> doc.ownerDocument is None
True
";

static NAMESPACE_URI_PROP_DOC: &CStr = cr#"The namespace URI of this node, or None.

>>> import exi.dom
>>> exi.dom.parseString('<a xmlns="urn:a"/>').documentElement.namespaceURI
'urn:a'
>>> exi.dom.parseString('<a/>').documentElement.namespaceURI is None
True
"#;

static PREFIX_PROP_DOC: &CStr = cr#"The namespace prefix of this node, or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<p:a xmlns:p="urn:p"><b/></p:a>')
>>> root = doc.documentElement
>>> root.prefix
'p'
>>> root.firstChild.prefix is None
True
"#;

static LOCAL_NAME_PROP_DOC: &CStr = cr#"The local part of the qualified name of this node, or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<p:a xmlns:p="urn:p">text</p:a>')
>>> root = doc.documentElement
>>> root.localName
'a'
>>> root.firstChild.localName is None
True
"#;

static PROPS: &[ExiPyPropDef] = props! {
    "nodeType" => [node_type],
        NODE_TYPE_PROP_DOC;
    "nodeName" => [node_name], NODE_NAME_PROP_DOC;
    "nodeValue" => [
        node_value, |h, v| set_content(h, v, c"nodeValue must be str")
    ], NODE_VALUE_PROP_DOC;
    "parentNode" => [|h| linked(h, |d, n| d.parent(n))],
        PARENT_NODE_PROP_DOC;
    "childNodes" => [child_nodes], CHILD_NODES_PROP_DOC;
    "firstChild" => [|h| linked(h, |d, n| d.first_child(n))],
        FIRST_CHILD_PROP_DOC;
    "lastChild" => [|h| linked(h, |d, n| d.last_child(n))],
        LAST_CHILD_PROP_DOC;
    "previousSibling" => [|h| linked(h, |d, n| d.prev_sibling(n))],
        PREVIOUS_SIBLING_PROP_DOC;
    "nextSibling" => [|h| linked(h, |d, n| d.next_sibling(n))],
        NEXT_SIBLING_PROP_DOC;
    "attributes" => [attributes],
        ATTRIBUTES_PROP_DOC;
    "ownerDocument" => [|h| linked(h, |d, n| {
        Some(d.document_node()).filter(|&doc| doc != n)
    })], OWNER_DOCUMENT_PROP_DOC;
    "namespaceURI" => [|h| name_part(h, |n| filled(Some(n.uri())))],
        NAMESPACE_URI_PROP_DOC;
    "prefix" => [|h| name_part(h, |n| filled(n.prefix()))],
        PREFIX_PROP_DOC;
    "localName" => [|h| name_part(h, |n| Some(n.local_name()))],
        LOCAL_NAME_PROP_DOC;
};

/// Type descriptor for `exi.dom.Node`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(refuse c"Node cannot be instantiated directly"),
    methods: METHODS.as_ptr(),
    props: PROPS.as_ptr(),
    base_type: core::ptr::null(),
    ..subtype(c"Node", c"exi.dom.Node", DOC)
};
