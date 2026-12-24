"""Integration tests for exi.dom."""

import io
import pytest
import exi.dom as dom


SAMPLE_XSD = """\
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="reading">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="temp" type="xs:int"/>
      </xs:sequence>
      <xs:attribute name="unit" type="xs:string" use="required"/>
    </xs:complexType>
  </xs:element>
</xs:schema>
"""


def test_dom_constants_and_exceptions():
    assert dom.ELEMENT_NODE == 1
    assert dom.ATTRIBUTE_NODE == 2
    assert dom.TEXT_NODE == 3
    assert dom.PROCESSING_INSTRUCTION_NODE == 7
    assert dom.COMMENT_NODE == 8
    assert dom.DOCUMENT_NODE == 9
    assert dom.DOCUMENT_TYPE_NODE == 10
    assert dom.DOCUMENT_FRAGMENT_NODE == 11

    assert issubclass(dom.HierarchyRequestErr, dom.DOMException)
    assert issubclass(dom.NotFoundErr, dom.DOMException)
    assert issubclass(dom.WrongDocumentErr, dom.DOMException)
    assert issubclass(dom.ValidationErr, dom.DOMException)
    assert issubclass(dom.SyntaxErr, dom.DOMException)


def test_create_and_manipulate_document():
    doc = dom.Document()
    assert doc.documentElement is None

    root = doc.createElement("catalog")
    doc.appendChild(root)
    assert doc.documentElement.isSameNode(root)

    b1 = doc.createElement("book")
    b1.setAttribute("id", "b1")
    b1.appendChild(doc.createTextNode("EXI Guide"))
    root.appendChild(b1)

    b2 = doc.createElement("book")
    b2.setAttribute("id", "b2")
    root.insertBefore(b2, b1)

    assert len(root.childNodes) == 2
    assert root.firstChild.getAttribute("id") == "b2"
    assert root.lastChild.getAttribute("id") == "b1"
    assert doc.getElementById("b1").firstChild.data == "EXI Guide"

    # Replace and remove
    b3 = doc.createElement("book")
    b3.setAttribute("id", "b3")
    old = root.replaceChild(b3, b2)
    assert old.getAttribute("id") == "b2"
    root.removeChild(b3)
    assert len(root.childNodes) == 1
    assert doc.toxml() == '<catalog><book id="b1">EXI Guide</book></catalog>'


def test_namespaces_and_attributes():
    doc = dom.parseString('<p:root xmlns:p="urn:demo" p:id="10"><p:item k="v"/></p:root>')
    root = doc.documentElement
    assert root.namespaceURI == "urn:demo"
    assert root.prefix == "p"
    assert root.localName == "root"
    assert root.getAttributeNS("urn:demo", "id") == "10"
    assert root.hasAttributeNS("urn:demo", "id")

    items = doc.getElementsByTagNameNS("urn:demo", "item")
    assert len(items) == 1
    assert items[0].attributes["k"].value == "v"
    assert "k" in items[0].attributes


def test_text_comment_pi_fragment_and_normalize():
    doc = dom.Document()
    frag = doc.createDocumentFragment()
    t1 = doc.createTextNode("hel")
    t2 = doc.createTextNode("lo")
    c = doc.createComment(" note ")
    pi = doc.createProcessingInstruction("render", "fast")
    frag.appendChild(pi)
    frag.appendChild(c)
    frag.appendChild(t1)
    frag.appendChild(t2)

    root = doc.createElement("doc")
    doc.appendChild(root)
    root.appendChild(frag)

    assert t1.wholeText == "hello"
    t3 = t2.splitText(1)
    assert t2.data == "l"
    assert t3.data == "o"

    root.normalize()
    assert len(root.childNodes) == 3
    assert root.lastChild.data == "hello"


def test_import_and_clone_and_wrong_document():
    d1 = dom.parseString('<a><b>text</b></a>')
    d2 = dom.Document()
    with pytest.raises(dom.WrongDocumentErr):
        d2.appendChild(d1.documentElement)

    imported = d2.importNode(d1.documentElement, True)
    d2.appendChild(imported)
    assert d2.toxml() == "<a><b>text</b></a>"

    shallow = d1.documentElement.cloneNode(False)
    assert shallow.tagName == "a"
    assert not shallow.hasChildNodes()


def test_exi_roundtrip_and_schema_informed_parsing():
    doc = dom.parseString('<reading unit="C"><temp>22</temp></reading>', schema=SAMPLE_XSD, strict=True)
    assert doc.documentElement.getAttribute("unit") == "C"
    assert doc.getElementsByTagName("temp")[0].firstChild.data == "22"

    exi_bytes = doc.toexi(schema=SAMPLE_XSD, strict=True)
    assert isinstance(exi_bytes, bytes)

    doc2 = dom.parseString(exi_bytes, schema=SAMPLE_XSD, strict=True)
    assert doc2.toxml() == '<reading unit="C"><temp>22</temp></reading>'

    # Invalid against strict schema raises ValidationErr
    with pytest.raises(dom.ValidationErr):
        dom.parseString('<reading unit="C"><temp>not_an_int</temp></reading>', schema=SAMPLE_XSD, strict=True)


def test_parse_file_like_and_dom_implementation():
    doc = dom.parse(io.BytesIO(b"<root><x>1</x></root>"))
    assert doc.toxml() == "<root><x>1</x></root>"

    impl = dom.getDOMImplementation()
    dt = impl.createDocumentType("note", None, "note.dtd")
    d2 = impl.createDocument("urn:n", "n:note", dt)
    assert d2.doctype.name == "note"
    assert d2.doctype.systemId == "note.dtd"
    assert d2.documentElement.namespaceURI == "urn:n"


def test_unbound_method_checks_receiver_type():
    from exi import sax

    with pytest.raises(TypeError):
        dom.Element.getAttribute(sax.ContentHandler(), "id")

    document = dom.parseString("<root/>")
    with pytest.raises(TypeError):
        document.documentElement.appendChild(sax.ContentHandler())
    with pytest.raises(TypeError):
        document.documentElement.setAttributeNode(document)
    with pytest.raises(TypeError):
        dom.getDOMImplementation().createDocument(None, "root", document)


def test_removed_nodes_stay_usable():
    # As in minidom, a removed node keeps its value.
    doc = dom.parseString('<r xmlns:p="urn:p" a="1" b="2" p:c="3"/>')
    r = doc.documentElement
    a = r.getAttributeNode("a")
    r.removeAttribute("a")
    assert a.value == "1"
    c = r.getAttributeNodeNS("urn:p", "c")
    r.removeAttributeNS("urn:p", "c")
    assert c.value == "3"
    b = r.getAttributeNode("b")
    removed = r.attributes.removeNamedItemNS(None, "b")
    assert b.value == removed.value == "2"
    assert not r.hasAttributes()

    doc = dom.parseString("<r>x</r>")
    r = doc.documentElement
    empty = r.appendChild(doc.createTextNode(""))
    y = r.appendChild(doc.createTextNode("y"))
    r.normalize()
    assert r.firstChild.data == "xy"
    assert (empty.data, y.data) == ("", "y")


def test_properties_cannot_be_deleted():
    doc = dom.parseString("<a x='1'>t<!--c--><?p d?></a>")
    text, comment, pi = doc.documentElement.childNodes
    attr = doc.documentElement.getAttributeNode("x")
    for node, name in [
        (text, "data"),
        (comment, "nodeValue"),
        (pi, "target"),
        (attr, "value"),
    ]:
        with pytest.raises(AttributeError):
            delattr(node, name)
    assert doc.documentElement.toxml() == '<a x="1">t<!--c--><?p d?></a>'


def test_a_copied_fragment_is_a_fragment():
    doc, other = dom.parseString("<a/>"), dom.parseString("<z/>")
    fragment = doc.createDocumentFragment()
    fragment.appendChild(doc.createElement("b"))
    fragment.appendChild(doc.createTextNode("1 < 2"))
    copies = [
        fragment.cloneNode(True),
        doc.importNode(fragment, True),
        other.importNode(fragment, True),
    ]
    for copy in [fragment, *copies]:
        assert isinstance(copy, dom.DocumentFragment)
        assert copy.nodeType == dom.DOCUMENT_FRAGMENT_NODE
        assert copy.localName is None
        assert copy.toxml() == "<b/>1 &lt; 2"
        assert "__fragment" not in copy.toprettyxml()
    other.documentElement.appendChild(copies[2])
    assert other.toxml() == "<z><b/>1 &lt; 2</z>"
    assert fragment.cloneNode(False).childNodes.length == 0


def test_toprettyxml_escapes():
    text = (
        '<!DOCTYPE a SYSTEM "a.dtd"><a xmlns:p="u&amp;v" '
        'x="1 &lt; &quot;2&quot; &amp;&#10;&#9;">&lt;b/&gt; &amp;&#13;<b>'
        "1 &lt; 2 ]]&gt;</b></a>"
    )
    doc = dom.parseString(text)
    pretty = doc.toprettyxml(indent="", newl="")
    assert dom.parseString(pretty).toxml() == doc.toxml()
    assert "<!DOCTYPE a" in pretty
    assert doc.documentElement.childNodes.length == 2


def test_toxml_of_text():
    text = dom.Document().createTextNode("1 < 2 & ]]>\r")
    assert text.toxml() == "1 &lt; 2 &amp; ]]&gt;&#13;"
    assert text.toxml(encoding="utf-8") == text.toxml().encode()
    assert text.toprettyxml() == text.toxml() + "\n"


def test_nodes_are_equal_when_they_are_the_same_node():
    doc = dom.parseString("<a><b/><b/></a>")
    root = doc.documentElement
    first, second = root.childNodes
    assert root == doc.documentElement == first.parentNode
    assert doc == root.ownerDocument
    assert first in root.childNodes and first in [second, first]
    assert first != second and not first != root.firstChild
    assert len({first, second, root.firstChild, root.lastChild}) == 2
    assert first != dom.parseString("<a><b/></a>").documentElement.firstChild
    assert root != "a" and root != None and root != object()  # noqa: E711
    with pytest.raises(TypeError):
        first < second


def test_the_hash_of_a_node_outlives_changes():
    doc = dom.parseString("<a><b/></a>")
    node = doc.documentElement.firstChild
    seen = {node: "b"}
    node.setAttribute("x", "1")
    doc.documentElement.removeChild(node)
    assert seen[node] == "b"
    assert doc.documentElement.appendChild(node) == node
    assert seen[doc.documentElement.firstChild] == "b"
