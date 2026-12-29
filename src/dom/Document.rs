use alloc::collections::BTreeSet;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::CStr;

use exi::dom::{Document as ExiDocument, NodeId, NodeKind};
use exi::{Options, Writer, WriterConfig};

use crate::codec::{load_grammar_set, options_args, schema_arg};
use crate::ffi::{ExiPyMethodDef, ExiPyPropDef, ExiPyTypeDef};
use crate::value::{ExiPyVal, PyError, PyResult};

use super::Element::{get_elements_by_tag_name, get_elements_by_tag_name_ns};
use super::children::clone_node;
use super::inner::{DomDocInner, DomNodeHandle, dom_err, make_exi_name};
use super::{DOMException, DOMImplementation, Node};

static DOC: &CStr = c"Document()

Represents an entire XML or EXI document.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> root = doc.createElement('catalog')
>>> _ = doc.appendChild(root)
>>> _ = root.appendChild(doc.createElement('book'))
>>> doc.toxml()
'<catalog><book/></catalog>'
>>> str(doc)
'<DOM Document>'
";

static CREATE_ELEM_DOC: &CStr = c"createElement(tagName)

Create an Element node with the given tag name.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> doc.createElement('item').tagName
'item'
";

static CREATE_ELEM_NS_DOC: &CStr =
    c"createElementNS(namespaceURI, qualifiedName)

Create an Element node with a namespace URI and qualified name.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> el = doc.createElementNS('urn:x', 'x:item')
>>> (el.namespaceURI, el.localName)
('urn:x', 'item')
";

static CREATE_TEXT_DOC: &CStr = c"createTextNode(data)

Create a Text node with the given string data.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> doc.createTextNode('hello').data
'hello'
";

static CREATE_COMMENT_DOC: &CStr = c"createComment(data)

Create a Comment node.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> doc.createComment(' note ').data
' note '
";

static CREATE_PI_DOC: &CStr = c"createProcessingInstruction(target, data)

Create a ProcessingInstruction node.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> doc.createProcessingInstruction('pi', 'x').target
'pi'
";

static CREATE_ATTR_DOC: &CStr = c"createAttribute(name)

Create a detached Attr node.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> doc.createAttribute('id').name
'id'
";

static CREATE_ATTR_NS_DOC: &CStr =
    c"createAttributeNS(namespaceURI, qualifiedName)

Create a detached namespace-qualified Attr node.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> a = doc.createAttributeNS('urn:x', 'x:id')
>>> (a.namespaceURI, a.localName)
('urn:x', 'id')
";

static CREATE_FRAG_DOC: &CStr = c"createDocumentFragment()

Create an empty DocumentFragment node.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> doc.createDocumentFragment().nodeType == exi.dom.DOCUMENT_FRAGMENT_NODE
True
";

static IMPORT_NODE_DOC: &CStr = c"importNode(node, deep=False)

Import a node from another document into this document.

>>> import exi.dom
>>> d1 = exi.dom.parseString('<a><b>hi</b></a>')
>>> d2 = exi.dom.Document()
>>> imp = d2.importNode(d1.documentElement, True)
>>> imp.toxml()
'<a><b>hi</b></a>'
";

static GET_ELEMS_DOC: &CStr = c"getElementsByTagName(name)

Return a NodeList of all elements in the document with tag name 'name'.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b/><b/></a>')
>>> len(doc.getElementsByTagName('b'))
2
";

static GET_ELEMS_NS_DOC: &CStr =
    cr#"getElementsByTagNameNS(namespaceURI, localName)

Return a NodeList of all elements matching (namespaceURI, localName).

>>> import exi.dom
>>> doc = exi.dom.parseString('<a xmlns="urn:x"><b/></a>')
>>> len(doc.getElementsByTagNameNS('urn:x', 'b'))
1
"#;

static GET_BY_ID_DOC: &CStr = cr#"getElementById(elementId)

Return the first element with an 'id' or 'xml:id' attribute matching elementId,
or one that setIdAttribute() marked, or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a><b id="target"/></a>')
>>> doc.getElementById('target').tagName
'b'
"#;

static TOEXI_DOC: &CStr =
    cr#"toexi(schema=None, strict=False, coding='bit-packed', preserve=())

Serialize this Document to EXI bytes.

schema is XSD text or the bytes of an .exig file. coding is 'bit-packed',
'byte-aligned', 'pre-compression' or 'compression'. EXI leaves out comments,
processing instructions, the DTD and prefixes unless preserve names them:
'comments', 'pis', 'dtd', 'prefixes', or 'lexical' for values as written.

>>> import exi.dom
>>> doc = exi.dom.parseString('<root><x>1</x></root>')
>>> exi_bytes = doc.toexi()
>>> exi.dom.parseString(exi_bytes).toxml()
'<root><x>1</x></root>'
>>> doc = exi.dom.parseString('<a><!--note--></a>')
>>> exi.dom.parseString(doc.toexi(preserve=['comments'])).toxml()
'<a><!--note--></a>'

A schema makes the EXI smaller, and its reader needs the same one. strict
allows only what is valid by it:

>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...     <xs:element name="n" type="xs:int"/></xs:schema>'''
>>> doc = exi.dom.parseString('<n>007</n>')
>>> packet = doc.toexi(schema=xsd, strict=True)
>>> len(packet) < len(doc.toexi())
True
>>> exi.dom.parseString(packet, schema=xsd).toxml()
'<n>7</n>'
>>> packet = doc.toexi(schema=xsd, preserve=['lexical'])
>>> exi.dom.parseString(packet, schema=xsd).toxml()
'<n>007</n>'

Compression is for larger documents:

>>> doc = exi.dom.parseString('<r>' + '<x>some text</x>' * 100 + '</r>')
>>> len(doc.toexi(coding='compression')) < len(doc.toexi())
True
"#;

const DATA: &CStr = c"data must be str";

fn new(_: &[ExiPyVal; 0]) -> PyResult {
    let h = DomDocInner::new_empty(c"failed to allocate Document")?;
    Ok(h.into_object())
}

/// Reads `(namespaceURI, qualifiedName)` arguments.
fn name_args([uri, qname]: &[ExiPyVal; 2]) -> PyResult<exi::Name<'_>> {
    let uri = uri.opt_text(c"uri must be str or None")?;
    Ok(make_exi_name(uri, qname.text(c"qualifiedName must be str")?))
}

/// Adds a node with `make` and returns its Python object.
fn create(
    h: &DomNodeHandle,
    make: impl FnOnce(&mut ExiDocument<'static>) -> exi::Result<NodeId>,
) -> PyResult {
    let id = make(&mut h.tree_mut())?;
    Ok(h.wrap(id))
}

fn create_element(h: &DomNodeHandle, [tag]: &[ExiPyVal; 1]) -> PyResult {
    let tag = tag.text(c"tagName must be str")?;
    create(h, |doc| doc.new_element(tag))
}

fn create_element_ns(h: &DomNodeHandle, args: &[ExiPyVal; 2]) -> PyResult {
    let name = name_args(args)?;
    create(h, |doc| doc.new_element(name))
}

fn create_text_node(h: &DomNodeHandle, [data]: &[ExiPyVal; 1]) -> PyResult {
    let data = data.text(DATA)?;
    create(h, |doc| Ok(doc.new_text(data)))
}

fn create_comment(h: &DomNodeHandle, [data]: &[ExiPyVal; 1]) -> PyResult {
    let data = data.text(DATA)?;
    create(h, |doc| Ok(doc.new_comment(data)))
}

fn create_pi(h: &DomNodeHandle, [target, data]: &[ExiPyVal; 2]) -> PyResult {
    let (target, data) =
        (target.text(c"target must be str")?, data.text(DATA)?);
    create(h, |doc| Ok(doc.new_pi(target, data)))
}

fn create_attribute(h: &DomNodeHandle, [name]: &[ExiPyVal; 1]) -> PyResult {
    let name = name.text(c"name must be str")?;
    create(h, |doc| doc.new_attribute(name, ""))
}

fn create_attribute_ns(h: &DomNodeHandle, args: &[ExiPyVal; 2]) -> PyResult {
    let name = name_args(args)?;
    create(h, |doc| doc.new_attribute(name, ""))
}

/// A fragment is an element that the document has marked as one.
fn create_fragment(h: &DomNodeHandle, _: &[ExiPyVal; 0]) -> PyResult {
    let id = h.tree_mut().new_element("__fragment")?;
    h.doc.borrow_mut().mark_fragment(id);
    Ok(h.wrap(id))
}

fn import_node(h: &DomNodeHandle, [node, deep]: &[ExiPyVal; 2]) -> PyResult {
    let Some(node) = node.set() else {
        return Err(PyError::type_error(
            c"importNode() missing required argument: 'node'",
        ));
    };
    let node = Node::node_arg(node, c"expected Node")?;
    let deep = deep.flag(c"deep must be bool")?;
    if Rc::ptr_eq(&h.doc, &node.doc) {
        return clone_node(node, &[deep.into()]);
    }
    let copy = h.tree_mut().import(&node.tree(), node.node, deep)?;
    if node.is_fragment(node.node) {
        h.doc.borrow_mut().mark_fragment(copy);
    }
    Ok(h.wrap(copy))
}

const XML_ID: (&str, &str) = ("http://www.w3.org/XML/1998/namespace", "id");

/// The first element below `node` with an `id`, an `xml:id` or an
/// attribute in `marked` that is `id`.
fn find_id(
    doc: &ExiDocument<'static>,
    marked: &BTreeSet<NodeId>,
    node: NodeId,
    id: &str,
) -> Option<NodeId> {
    let is_id = |k| {
        !marked.is_empty()
            && doc
                .attributes(k)
                .any(|a| marked.contains(&a) && doc.content(a) == id)
    };
    doc.children(node).filter(|&k| doc.kind(k) == NodeKind::Element).find_map(
        |k| {
            if doc.attribute(k, "id").as_deref() == Some(id)
                || doc.attribute(k, XML_ID).as_deref() == Some(id)
                || is_id(k)
            {
                return Some(k);
            }
            find_id(doc, marked, k, id)
        },
    )
}

fn get_element_by_id(
    h: &DomNodeHandle,
    [id]: &[ExiPyVal; 1],
) -> PyResult<Option<ExiPyVal>> {
    let id = id.text(c"elementId must be str")?;
    let found = find_id(&h.tree(), &h.doc.borrow().ids, h.node, id);
    Ok(found.map(|n| h.wrap(n)))
}

fn toexi(
    h: &DomNodeHandle,
    [schema, strict, coding, preserve]: &[ExiPyVal; 4],
) -> PyResult {
    let options = options_args([strict, coding, preserve])?;
    let octets = encode(h, schema_arg(schema)?, options)?;
    Ok(ExiPyVal::bytes(octets))
}

/// The document as EXI 1.0.
pub(super) fn encode(
    h: &DomNodeHandle,
    schema: Option<&[u8]>,
    options: Options,
) -> exi::Result<Vec<u8>> {
    let set = load_grammar_set(schema)?;
    let doc = h.tree();
    let grammars = set.attach(doc.strings())?;
    let config = WriterConfig::new(options, &grammars);
    let mut w = Writer::new(Vec::new(), config)?;
    doc.write(&mut w)?;
    Ok(w.into_sink())
}

fn doctype(h: &DomNodeHandle) -> Option<ExiPyVal> {
    Node::linked(h, |d, n| {
        d.children(n).find(|&k| d.kind(k) == NodeKind::Doctype)
    })
}

fn document_uri(h: &DomNodeHandle) -> Option<String> {
    h.tree().url().map(String::from)
}

fn set_document_uri(h: &DomNodeHandle, uri: &ExiPyVal) -> PyResult<()> {
    h.tree_mut().set_url(uri.text(c"documentURI must be str")?);
    Ok(())
}

fn set_xml_version(h: &DomNodeHandle, version: &ExiPyVal) -> PyResult<()> {
    let xml11 = match version.text(c"xmlVersion must be str")? {
        "1.0" => false,
        "1.1" => true,
        _ => {
            let msg = "xmlVersion must be '1.0' or '1.1'";
            return Err(dom_err(&DOMException::NotSupportedErr::TYPE_DEF, msg));
        }
    };
    h.doc.borrow_mut().xml11 = xml11;
    Ok(())
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "createElement"(1) => create_element, CREATE_ELEM_DOC;
    "createElementNS"(2) => create_element_ns, CREATE_ELEM_NS_DOC;
    "createTextNode"(1) => create_text_node, CREATE_TEXT_DOC;
    "createComment"(1) => create_comment, CREATE_COMMENT_DOC;
    "createProcessingInstruction"(2) => create_pi, CREATE_PI_DOC;
    "createAttribute"(1) => create_attribute, CREATE_ATTR_DOC;
    "createAttributeNS"(2) => create_attribute_ns, CREATE_ATTR_NS_DOC;
    "createDocumentFragment"(0) => create_fragment, CREATE_FRAG_DOC;
    "importNode"["node", "deep"] => import_node, IMPORT_NODE_DOC;
    "getElementsByTagName"(1) => get_elements_by_tag_name, GET_ELEMS_DOC;
    "getElementsByTagNameNS"(2) => get_elements_by_tag_name_ns, GET_ELEMS_NS_DOC;
    "getElementById"(1) => get_element_by_id, GET_BY_ID_DOC;
    "toexi"["schema", "strict", "coding", "preserve"] => toexi, TOEXI_DOC;
};

static DOCUMENT_ELEMENT_PROP_DOC: &CStr = c"The root Element of the document, or None.

>>> import exi.dom
>>> exi.dom.parseString('<a/>').documentElement.tagName
'a'
>>> exi.dom.Document().documentElement is None
True
";

static DOCTYPE_PROP_DOC: &CStr = c"The DocumentType node, or None.

>>> import exi.dom
>>> exi.dom.parseString('<!DOCTYPE a><a/>').doctype.name
'a'
>>> exi.dom.parseString('<a/>').doctype is None
True
";

static DOCUMENT_URI_PROP_DOC: &CStr = c"The URI of the document, or None. XPath's document-uri() is this.

>>> import exi.dom, exi.xpath
>>> doc = exi.dom.parseString('<a/>')
>>> doc.documentURI is None
True
>>> doc.documentURI = 'urn:a'
>>> exi.xpath.evaluate('document-uri(/)', doc)
['urn:a']
";

static XML_VERSION_PROP_DOC: &CStr = cr#"The version of XML, '1.0' or '1.1'. toxml() writes it, and XML 1.1 can hold
control characters.

>>> import exi.dom
>>> doc = exi.dom.parseString('<?xml version="1.1"?><a>&#1;</a>')
>>> doc.xmlVersion
'1.1'
>>> doc.toxml()
'<?xml version="1.1" ?><a>&#1;</a>'
>>> doc = exi.dom.parseString('<a/>')
>>> doc.xmlVersion
'1.0'
>>> doc.xmlVersion = '1.1'
>>> doc.toxml()
'<?xml version="1.1" ?><a/>'
"#;

static IMPLEMENTATION_PROP_DOC: &CStr = c"The DOMImplementation object for this document.

>>> import exi.dom
>>> exi.dom.Document().implementation.hasFeature('core', '2.0')
True
";

static PROPS: &[ExiPyPropDef] = props! {
    "documentElement" => [|h| Node::linked(h, |d, _| d.root())],
        DOCUMENT_ELEMENT_PROP_DOC;
    "doctype" => [doctype], DOCTYPE_PROP_DOC;
    "documentURI" => [document_uri, set_document_uri],
        DOCUMENT_URI_PROP_DOC;
    "xmlVersion" => [
        |h: &DomNodeHandle| if h.is_xml11() { "1.1" } else { "1.0" },
        set_xml_version
    ], XML_VERSION_PROP_DOC;
    "implementation" => [|()| DOMImplementation::implementation()],
        IMPLEMENTATION_PROP_DOC;
};

/// Type descriptor for `exi.dom.Document`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!("Document"(0) => new),
    methods: METHODS.as_ptr(),
    props: PROPS.as_ptr(),
    ..Node::subtype(c"Document", c"exi.dom.Document", DOC)
};
