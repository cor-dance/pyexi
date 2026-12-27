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


@pytest.mark.parametrize("encoding, octets", [
    ("iso-8859-1", b"\xe9 &#8364;"),
    ("cp1252", b"\xe9 \x80"),
    ("utf-8", b"\xc3\xa9 \xe2\x82\xac"),
    ("us-ascii", b"&#233; &#8364;"),
])
def test_output_is_in_the_encoding_it_declares(encoding, octets):
    # It used to be UTF-8 whatever the declaration said.
    doc = dom.parseString("<a>\xe9 \u20ac</a>")
    for out in (doc.toxml(encoding), doc.toprettyxml(encoding=encoding)):
        declaration = f'<?xml version="1.0" encoding="{encoding}" ?>'.encode()
        assert out.startswith(declaration)
        assert b"<a>" + octets + b"</a>" in out
    assert doc.documentElement.toxml(encoding) == b"<a>" + octets + b"</a>"


@pytest.mark.parametrize("encoding", ["iso-8859-1", "cp1252", "utf-8",
                                      "utf-16"])
def test_encoded_output_reads_back(encoding):
    doc = dom.parseString("<a>\xe9 \u20ac</a>")
    for out in (doc.toxml(encoding), doc.toprettyxml(encoding=encoding)):
        again = dom.parseString(out)
        assert again.documentElement.firstChild.data == "\xe9 \u20ac"


def test_unknown_output_encoding():
    doc = dom.parseString("<a/>")
    with pytest.raises(LookupError):
        doc.toxml("no-such-encoding")
    with pytest.raises(LookupError):
        doc.toprettyxml(encoding="no-such-encoding")


@pytest.mark.parametrize("encoding", ["iso-8859-1", "utf-16", "koi8-r"])
@pytest.mark.parametrize("schema", [None, "<xs:schema xmlns:xs="
                                    "'http://www.w3.org/2001/XMLSchema'/>"])
def test_str_input_is_text_whatever_it_declares(encoding, schema):
    # The text was decoded a second time, from the declared encoding.
    text = f'<?xml version="1.0" encoding="{encoding}"?><a>\xe9</a>'
    for doc in (dom.parseString(text, schema=schema),
                dom.parse(io.StringIO(text), schema=schema)):
        assert doc.documentElement.firstChild.data == "\xe9"


def fragment_of(doc, *names):
    fragment = doc.createDocumentFragment()
    for name in names:
        fragment.appendChild(doc.createElement(name))
    return fragment


@pytest.mark.parametrize("position, want", [
    (0, "<a><x/><y/><c/><d/></a>"),
    (1, "<a><b/><x/><y/><d/></a>"),
    (2, "<a><b/><c/><x/><y/></a>"),
])
def test_replace_child_with_a_fragment(position, want):
    doc = dom.parseString("<a><b/><c/><d/></a>")
    root = doc.documentElement
    fragment, old = fragment_of(doc, "x", "y"), root.childNodes[position]
    assert root.replaceChild(fragment, old) == old
    assert doc.toxml() == want
    assert old.parentNode is None
    assert not fragment.hasChildNodes()


def test_replace_child_with_an_empty_fragment():
    doc = dom.parseString("<a><b/><c/></a>")
    root = doc.documentElement
    root.replaceChild(doc.createDocumentFragment(), root.firstChild)
    assert doc.toxml() == "<a><c/></a>"


def test_replace_the_root_with_a_fragment():
    doc = dom.parseString("<!--1--><a/><!--2-->")
    doc.replaceChild(fragment_of(doc, "x"), doc.documentElement)
    assert doc.toxml() == "<!--1--><x/><!--2-->"


def test_a_fragment_that_does_not_fit_changes_nothing():
    doc = dom.parseString("<!--1--><a/><!--2-->")
    fragment = fragment_of(doc, "x", "y")
    for change in (
        lambda: doc.replaceChild(fragment, doc.documentElement),
        lambda: doc.replaceChild(fragment, doc.lastChild),
        lambda: doc.insertBefore(fragment, doc.lastChild),
        lambda: doc.appendChild(fragment),
    ):
        with pytest.raises(dom.HierarchyRequestErr):
            change()
        assert doc.toxml() == "<!--1--><a/><!--2-->"
        assert fragment.toxml() == "<x/><y/>"
    empty = dom.Document()
    fragment = fragment_of(empty, "x", "y")
    with pytest.raises(dom.HierarchyRequestErr):
        empty.appendChild(fragment)
    assert not empty.hasChildNodes()
    assert fragment.toxml() == "<x/><y/>"


def test_nodes_in_a_place_they_cannot_go():
    doc = dom.parseString("<a><b/>t</a>")
    root = doc.documentElement
    b, text = root.childNodes
    fragment = fragment_of(doc, "x")
    x = fragment.firstChild
    for change in (
        lambda: doc.appendChild(doc.createElement("second")),
        lambda: doc.insertBefore(doc.createElement("second"), root),
        lambda: doc.appendChild(doc.createTextNode("t")),
        lambda: b.appendChild(root),
        lambda: b.appendChild(b),
        lambda: text.appendChild(doc.createElement("c")),
        lambda: root.appendChild(doc),
        lambda: root.appendChild(doc.createAttribute("k")),
        lambda: root.replaceChild(root, b),
        lambda: x.appendChild(fragment),
        lambda: fragment.replaceChild(fragment, x),
    ):
        with pytest.raises(dom.HierarchyRequestErr):
            change()
    assert doc.toxml() == "<a><b/>t</a>"
    assert fragment.toxml() == "<x/>"


def attribute(doc, name, value, uri=None):
    attr = doc.createAttributeNS(uri, name) if uri else (
        doc.createAttribute(name))
    attr.value = value
    return attr


@pytest.mark.parametrize("put", [
    lambda e, attr: e.setAttributeNode(attr),
    lambda e, attr: e.setAttributeNodeNS(attr),
    lambda e, attr: e.attributes.setNamedItem(attr),
    lambda e, attr: e.attributes.setNamedItemNS(attr),
])
def test_setting_an_attribute_node_returns_the_old_one(put):
    doc = dom.parseString('<a xmlns:p="urn:p" x="1" p:x="2"/>')
    root = doc.documentElement
    held = root.getAttributeNode("x")
    new = attribute(doc, "x", "3")
    assert put(root, new) == held
    # The old node was freed, and any use of it an internal error.
    assert (held.value, held.ownerElement) == ("1", None)
    assert root.getAttribute("x") == "3"
    assert root.getAttributeNS("urn:p", "x") == "2"
    old = put(root, attribute(doc, "p:x", "4", "urn:p"))
    assert old.value == "2"
    assert root.getAttributeNS("urn:p", "x") == "4"
    assert put(root, attribute(doc, "y", "5")) is None
    # Its own attribute stays where it is.
    assert put(root, new) is None
    assert root.getAttribute("x") == "3"


def test_an_attribute_in_use_stays_on_its_element():
    doc = dom.parseString('<a x="1"><b x="2"/></a>')
    root = doc.documentElement
    attr = root.getAttributeNode("x")
    for put in (root.firstChild.setAttributeNode,
                root.firstChild.setAttributeNodeNS,
                root.firstChild.attributes.setNamedItem,
                root.firstChild.attributes.setNamedItemNS):
        with pytest.raises(dom.InuseAttributeErr):
            put(attr)
    assert doc.toxml() == '<a x="1"><b x="2"/></a>'
    root.removeAttributeNode(attr)
    root.firstChild.setAttributeNode(attr)
    assert doc.toxml() == '<a><b x="1"/></a>'


def test_set_id_attribute():
    doc = dom.parseString(
        '<a xmlns:p="urn:p"><b key="k"/><c p:key="n"/><d key="d"/></a>')
    b, c, d = doc.documentElement.childNodes
    assert doc.getElementById("k") is None
    b.setIdAttribute("key")
    c.setIdAttributeNS("urn:p", "key")
    assert doc.getElementById("k") == b
    assert doc.getElementById("n") == c
    assert doc.getElementById("d") is None
    b.setAttribute("key", "other")
    assert doc.getElementById("k") is None
    assert doc.getElementById("other") == b
    b.removeAttribute("key")
    assert doc.getElementById("other") is None
    with pytest.raises(dom.NotFoundErr):
        d.setIdAttribute("missing")
    with pytest.raises(dom.NotFoundErr):
        d.setIdAttributeNS("urn:p", "key")


def test_parse_a_file(tmp_path):
    path = tmp_path / "\xe9 a.xml"
    path.write_bytes(b"<a>1</a>")
    assert dom.parse(str(path)).toxml() == "<a>1</a>"
    with pytest.raises(RuntimeError, match="read file"):
        dom.parse(str(tmp_path / "missing.xml"))


def test_parse_bad_arguments():
    class Numbers:
        def read(self):
            return 5

    for bad in (5, None, Numbers()):
        with pytest.raises(TypeError):
            dom.parse(bad)
    with pytest.raises(TypeError):
        dom.parseString(5)
    with pytest.raises(TypeError):
        dom.parseString("<a/>", strict="yes")
    with pytest.raises(dom.SyntaxErr):
        dom.parseString("<a>")


def test_text_data():
    doc = dom.parseString("<a>hello\U0001f600w</a>")
    text = doc.documentElement.firstChild
    # Positions count characters, not bytes.
    assert text.length == 7
    assert text.substringData(4, 3) == "o\U0001f600w"
    assert text.substringData(5, 99) == "\U0001f600w"
    text.appendData("!")
    text.insertData(0, ">")
    assert text.data == ">hello\U0001f600w!"
    text.deleteData(0, 2)
    text.replaceData(4, 1, "?")
    assert doc.toxml() == "<a>ello?w!</a>"


@pytest.mark.parametrize("change", [
    lambda text, at: text.substringData(at, 1),
    lambda text, at: text.insertData(at, "x"),
    lambda text, at: text.deleteData(at, 1),
    lambda text, at: text.replaceData(at, 1, "x"),
    lambda text, at: text.splitText(at),
])
def test_text_positions_out_of_range(change):
    text = dom.parseString("<a>abc</a>").documentElement.firstChild
    for at in (4, -1):
        with pytest.raises(dom.IndexSizeErr) as e:
            change(text, at)
        assert e.value.code == dom.INDEX_SIZE_ERR
    assert text.data == "abc"


def test_named_node_map():
    doc = dom.parseString('<a xmlns:p="urn:p" x="1" p:y="2"/>')
    attrs = doc.documentElement.attributes
    assert len(attrs) == attrs.length == 2
    assert [attrs.item(i) and attrs.item(i).name for i in (0, 1, 2, -1)] == [
        "x", "p:y", None, None]
    assert (attrs[0].name, attrs[-1].name) == ("x", "p:y")
    assert attrs["p:y"] == attrs.getNamedItemNS("urn:p", "y")
    assert attrs.getNamedItem("x").value == "1"
    assert attrs.getNamedItem("z") is None
    assert attrs.getNamedItemNS("urn:p", "x") is None
    assert "x" in attrs and "z" not in attrs
    assert dict(attrs.items()) == {"x": "1", "p:y": "2"}
    assert (list(attrs.keys()), list(attrs.values())) == (
        ["x", "p:y"], ["1", "2"])
    with pytest.raises(IndexError):
        attrs[2]
    with pytest.raises(KeyError):
        attrs["z"]
    with pytest.raises(TypeError):
        attrs[1.5]
    with pytest.raises(dom.NotFoundErr):
        attrs.removeNamedItem("z")
    with pytest.raises(dom.NotFoundErr):
        attrs.removeNamedItemNS("urn:p", "x")
    assert attrs.removeNamedItem("x").value == "1"
    assert attrs.removeNamedItemNS("urn:p", "y").value == "2"
    assert len(attrs) == 0


def test_elements_and_attributes_in_namespaces():
    doc = dom.Document()
    root = doc.appendChild(doc.createElementNS("urn:a", "p:a"))
    assert (root.tagName, root.prefix, root.localName) == ("p:a", "p", "a")
    root.setAttributeNS("urn:b", "q:x", "1")
    root.setAttributeNS("urn:b", "q:x", "2")
    root.setAttributeNS(None, "x", "3")
    attr = root.getAttributeNodeNS("urn:b", "x")
    assert (attr.value, attr.namespaceURI, attr.localName) == (
        "2", "urn:b", "x")
    assert root.getAttributeNodeNS("urn:b", "y") is None
    again = dom.parseString(doc.toxml()).documentElement
    assert (again.namespaceURI, again.localName) == ("urn:a", "a")
    assert again.getAttributeNS("urn:b", "x") == "2"
    assert again.getAttribute("x") == "3"
    root.removeAttributeNS("urn:b", "x")
    assert not root.hasAttributeNS("urn:b", "x")
    assert root.getAttributeNS("urn:b", "x") == ""


def test_siblings_and_unlink():
    doc = dom.parseString("<a><b/>t<c/></a>")
    b, text, c = doc.documentElement.childNodes
    assert (c.previousSibling, text.previousSibling) == (text, b)
    assert b.previousSibling is None and c.nextSibling is None
    text.unlink()
    assert c.previousSibling == b
    assert text.parentNode is None
    assert doc.toxml() == "<a><b/><c/></a>"


def test_nodes_that_are_not_children():
    doc = dom.parseString("<a><b/></a>")
    root, other = doc.documentElement, doc.createElement("c")
    for change in (
        lambda: root.insertBefore(doc.createElement("d"), other),
        lambda: root.replaceChild(doc.createElement("d"), other),
        lambda: root.removeChild(other),
        lambda: root.removeAttributeNode(doc.createAttribute("x")),
    ):
        with pytest.raises(dom.NotFoundErr):
            change()
    assert doc.toxml() == "<a><b/></a>"


def test_insert_before():
    doc = dom.parseString("<a><b/></a>")
    root = doc.documentElement
    root.insertBefore(fragment_of(doc, "x", "y"), root.firstChild)
    root.insertBefore(doc.createElement("z"), None)
    assert doc.toxml() == "<a><x/><y/><b/><z/></a>"


def test_toprettyxml_of_every_kind():
    doc = dom.parseString("<a><!--c--><?p d?><?q?>t<b><c/></b></a>")
    assert doc.toprettyxml(indent=" ", newl="|") == (
        '<?xml version="1.0" ?>|<a>| <!--c-->| <?p d?>| <?q?>| t| <b>|'
        "  <c/>| </b>|</a>|")


# The .exig file for R_XSD, from exi 0.5.0: exi compile r.xsd -o r.exig
R_XSD = """<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
<xs:element name="r"><xs:complexType><xs:sequence>
<xs:element name="v" type="xs:int"/></xs:sequence></xs:complexType>
</xs:element></xs:schema>"""
R_EXIG = bytes.fromhex(
    "a00049000101000200000372000003760101140101010008000100010900040901"
    "010000012e000001011d000101000001")


def test_exig_schemas():
    from exi import sax

    text = "<r><v>7</v></r>"
    doc = dom.parseString(text, schema=R_EXIG, strict=True)
    packet = doc.toexi(schema=R_EXIG)
    assert packet == doc.toexi(schema=R_XSD)
    assert len(packet) < len(doc.toexi())
    assert dom.parseString(packet, schema=R_EXIG).toxml() == text
    out = io.StringIO()
    sax.parseString(packet, sax.XMLGenerator(out, "utf-8"), schema=R_EXIG)
    assert out.getvalue().endswith(text)
    out = io.BytesIO()
    sax.parseString(text, sax.EXIGenerator(out, schema=R_EXIG))
    assert out.getvalue() == packet
    with pytest.raises(dom.ValidationErr):
        dom.parseString("<r><v>x</v></r>", schema=R_EXIG, strict=True)
    for bad in (R_EXIG[:9], b"junk"):
        with pytest.raises(dom.DOMException):
            dom.parseString(text, schema=bad)


def test_preserve_lexical():
    doc = dom.parseString("<r><v>007</v></r>")
    for preserve, want in (((), "7"), (["lexical"], "007")):
        packet = doc.toexi(schema=R_XSD, preserve=preserve)
        again = dom.parseString(packet, schema=R_XSD)
        assert again.documentElement.firstChild.firstChild.data == want
