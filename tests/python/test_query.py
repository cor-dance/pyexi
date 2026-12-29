"""Integration tests for exi.xpath, exi.xquery and exi.xslt."""

import gc
import math
import threading
from decimal import Decimal

import pytest
from exi import dom, xpath, xquery, xslt

XSL = 'version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"'


def sheet(body, **kwargs):
    return xslt.Stylesheet(
        f"<xsl:stylesheet {XSL}>{body}</xsl:stylesheet>", **kwargs
    )


# Values


@pytest.mark.parametrize(
    "value",
    [
        True,
        False,
        0,
        -7,
        2**63,
        -(10**40),
        1.5,
        1e300,
        5e-324,
        0.1,
        math.inf,
        Decimal("1.25"),
        Decimal("123456789012345678901234567890.5"),
        "",
        "\N{SHAVIAN LETTER PEEP}\0",
        b"\x00\xff",
        {"a": 1, "b": None, "c": [1, 2]},
        {},
    ],
)
def test_values_round_trip(value):
    [out] = xpath.evaluate("$v", variables={"v": value})
    assert out == value
    assert type(out) is type(value)


def test_sequences_and_arrays():
    assert xpath.evaluate("$v", variables={"v": None}) == []
    assert xpath.evaluate("$v", variables={"v": [1, "a", None]}) == [1, "a"]
    assert xpath.evaluate("$v", variables={"v": (1, [2, [3]])}) == [1, [2, [3]]]
    assert xpath.evaluate("[1, (), (2, 3)]") == [[1, None, [2, 3]]]
    [nan] = xpath.evaluate("number('x')")
    assert math.isnan(nan)
    [exp] = xpath.evaluate("$v", variables={"v": Decimal("1E+3")})
    assert exp == 1000


def test_jnodes():
    assert xpath.evaluate("/a/b", {"a": {"b": 42}}) == [42]
    assert xpath.evaluate('jtree(map { "a": 1 })') == [{"a": 1}]
    assert xpath.evaluate(
        'jtree(map { "a": (), "b": (1, 2) })/(a, b)'
    ) == [None, [1, 2]]


def test_other_atomic_types():
    assert xpath.evaluate("xs:date('2026-12-21')") == ["2026-12-21"]
    assert xpath.evaluate("xs:hexBinary('00FF')") == [b"\x00\xff"]
    names = xpath.evaluate(
        "node-name(/*), xs:QName('b')", dom.parseString("<a xmlns='urn:a'/>")
    )
    assert names == [("urn:a", "a"), (None, "b")]


def test_values_without_an_equivalent():
    loop = []
    loop.append(loop)
    for bad in (loop, Decimal("NaN")):
        with pytest.raises(ValueError):
            xpath.evaluate("$v", variables={"v": bad})
    for bad in (object(), {(1, 2): 3}, {1, 2}):
        with pytest.raises(TypeError):
            xpath.evaluate("$v", variables={"v": bad})
    # True and 1 are one key in a dict: an entry would be lost.
    with pytest.raises(xpath.XPathError):
        xpath.evaluate("map { true(): 'a', 1: 'b' }")
    with pytest.raises(xpath.XPathError):
        xpath.evaluate("function($x) { $x }")


# Nodes


def test_selected_nodes_are_live():
    doc = dom.parseString('<a><b id="1">x</b><!--c--><?p d?></a>')
    a, b, attr, text, comment, pi, root = xpath.evaluate(
        "/a, //b, //@id, //b/text(), //comment(), //processing-instruction(), /",
        doc,
    )
    assert b.isSameNode(doc.getElementsByTagName("b")[0])
    assert root.isSameNode(doc)
    assert (text.data, comment.data, pi.target) == ("x", "c", "p")
    assert attr.ownerElement.isSameNode(b)
    attr.value = "2"
    a.removeChild(comment)
    assert doc.toxml() == '<a><b id="2">x</b><?p d?></a>'


def test_nodes_of_two_documents():
    one, two = dom.parseString("<a><x/></a>"), dom.parseString("<b><x/></b>")
    x1, x2 = xpath.evaluate("//x, $d//x", one, variables={"d": two})
    assert (x1.parentNode.tagName, x2.parentNode.tagName) == ("a", "b")
    assert x2.ownerDocument.isSameNode(two)
    assert xpath.evaluate("deep-equal(//x, $d//x)", one, None, {"d": two}) == [
        True
    ]


def test_context():
    doc = dom.parseString("<a><b><c/></b></a>")
    [b] = xpath.evaluate("/a/b", doc)
    assert [n.tagName for n in xpath.evaluate("c", b)] == ["c"]
    assert xpath.evaluate(". + 1", 41) == [42]
    with pytest.raises(xpath.XPathError) as e:
        xpath.evaluate("/a")
    assert e.value.code == "XPDY0002"
    with pytest.raises(TypeError):
        xpath.evaluate(".", [1, 2])


def test_namespaces():
    doc = dom.parseString('<a xmlns="urn:a" xmlns:p="urn:p"><p:b/></a>')
    ns = {None: "urn:a", "q": "urn:p"}
    assert len(xpath.evaluate("/a/q:b", doc, ns)) == 1
    assert xpath.evaluate("/a", doc) == []
    assert ("p", "urn:p") in xpath.evaluate("/*/namespace::*", doc)
    with pytest.raises(xpath.XPathError) as e:
        xpath.evaluate("/z:a", doc)
    assert e.value.code == "XPST0081"
    assert xpath.evaluate("$n:v", None, {"n": "urn:n"}, {"{urn:n}v": 1}) == [1]


def test_built_nodes_keep_their_relations():
    doc = dom.parseString("<src><i/></src>")
    e, b, attr, text, own = xquery.evaluate(
        """let $e := <a k="v">t<b/><c><d/></c></a>
           return ($e, $e/b, $e/@k, $e/text(), //i)""",
        doc,
    )
    assert b.parentNode.isSameNode(e)
    assert attr.ownerElement.isSameNode(e)
    assert (attr.value, text.data) == ("v", "t")
    assert e.parentNode is None
    assert own.ownerDocument.isSameNode(doc)
    assert not e.ownerDocument.isSameNode(doc)
    # A built node outlives what made it, and joins any document.
    doc.documentElement.appendChild(doc.importNode(e, True))
    del doc, own, b, attr, text
    gc.collect()
    assert e.toxml() == '<a k="v">t<b/><c><d/></c></a>'


def test_built_nodes_without_a_parent():
    attr, text, comment, d = xquery.evaluate(
        """attribute k { 1 }, text { "t" }, comment { "c" },
           document { <r><s/></r> }"""
    )
    assert (attr.name, attr.value, attr.ownerElement) == ("k", "1", None)
    assert (text.data, comment.data) == ("t", "c")
    assert d.toxml() == "<r><s/></r>"
    assert d.documentElement.tagName == "r"
    # Two results, each with a tree of its own.
    x, y = xquery.evaluate("for $n in 1 to 2 return <x>{$n}</x>")
    assert (x.toxml(), y.toxml()) == ("<x>1</x>", "<x>2</x>")


def test_built_nodes_in_variables_and_functions():
    # exege 0.2 returned nodes of the source document here.
    doc = dom.parseString("<src><i/></src>")
    query = """declare function local:f() { <f><g/></f> };
               declare variable $v := <v/>;
               local:f(), $v, local:f()/g"""
    assert [n.toxml() for n in xquery.evaluate(query, doc)] == [
        "<f><g/></f>",
        "<v/>",
        "<g/>",
    ]


def test_wide_and_deep_results():
    n = 20_000
    nodes = xquery.evaluate(f"<a>{{for $i in 1 to {n} return <b/>}}</a>/b")
    assert len(nodes) == n
    assert nodes[-1].nextSibling is None
    assert nodes[0].nextSibling.isSameNode(nodes[1])


# Documents


def test_documents():
    other = dom.parseString("<o><i/></o>")
    documents = {
        "urn:doc": other,
        "urn:text": "<t>1</t>",
        "urn:exi": other.toexi(),
        "urn:plain": "plain",
    }
    i, t, count, plain = xpath.evaluate(
        """doc('urn:doc')//i, string(doc('urn:text')),
           count(doc('urn:exi')//i), unparsed-text('urn:plain')""",
        documents=documents,
    )
    assert i.ownerDocument.isSameNode(other)
    assert (t, count, plain) == ("1", 1, "plain")
    assert other.documentURI == "urn:doc"
    assert xpath.evaluate("document-uri(/)", other) == ["urn:doc"]
    with pytest.raises(ValueError):
        xpath.evaluate("1", documents={"urn:again": other})


def test_nothing_is_read_from_disk(tmp_path):
    path = tmp_path / "secret.xml"
    path.write_text("<secret/>")
    uri = path.as_uri()
    for expression in (f"doc('{uri}')", f"unparsed-text('{uri}')"):
        with pytest.raises(xpath.XPathError):
            xpath.evaluate(expression)
        with pytest.raises(xquery.XQueryError):
            xquery.evaluate(expression)
    assert xpath.evaluate(f"doc-available('{uri}')") == [False]
    assert xpath.evaluate("environment-variable('PATH')") == []


def test_base_uri():
    x = xpath.XPath("doc('b.xml')/b", base_uri="http://example.com/a.xml")
    assert len(x.evaluate(documents={"http://example.com/b.xml": "<b/>"})) == 1


def test_doctype_is_not_a_node():
    text = '<!DOCTYPE r [<!ENTITY e "x">]><r>&e;</r>'
    [doc] = xpath.evaluate("doc('urn:d')", documents={"urn:d": text})
    assert doc.documentElement.firstChild.data == "x"


# Errors and limits


def test_errors():
    assert issubclass(xquery.XQueryError, xpath.XPathError)
    assert issubclass(xslt.XSLTError, xpath.XPathError)
    with pytest.raises(xpath.XPathError) as e:
        xpath.XPath("//a[")
    assert e.value.code == "XPST0003"
    assert "XPST0003" in str(e.value)
    with pytest.raises(xquery.XQueryError) as e:
        xquery.XQuery("for $x in")
    assert e.value.code == "XPST0003"
    with pytest.raises(dom.DOMException):
        xslt.Stylesheet("<not xml")
    error = xpath.XPathError("m", "C")
    assert (str(error), error.code) == ("m", "C")
    for bad in (None, 1, b"1"):
        with pytest.raises((TypeError, xpath.XPathError)):
            xpath.XPath(bad).evaluate(1, max_items="x")


def test_max_items():
    x = xpath.XPath("count(for $i in 1 to 50 return $i)")
    assert x.evaluate(max_items=None) == [50]
    with pytest.raises(xpath.XPathError):
        x.evaluate(max_items=10)
    with pytest.raises(ValueError):
        x.evaluate(max_items=-1)


def test_endless_recursion_is_an_error():
    query = "declare function local:f($n) { 1 + local:f($n + 1) }; local:f(0)"
    caught = []

    def run():
        try:
            xquery.evaluate(query)
        except xquery.XQueryError as e:
            caught.append(e)

    run()
    thread = threading.Thread(target=run)
    thread.start()
    thread.join()
    assert len(caught) == 2


def test_deeply_nested_source():
    n = 1_999
    assert xpath.evaluate("(" * n + "1" + ")" * n) == [1]
    assert xquery.evaluate("(" * n + "1" + ")" * n) == [1]
    assert xpath.evaluate("+".join(["1"] * n)) == [n]
    s = sheet(
        f"""<xsl:template name="xsl:initial-template">
           <a><xsl:value-of select="{"(" * n}1{")" * n}"/></a>
           </xsl:template>"""
    )
    assert s.transform().document.toxml() == "<a>1</a>"


def test_source_nested_too_deeply_is_an_error():
    source = "(" * 100_000 + "1" + ")" * 100_000
    with pytest.raises(xpath.XPathError, match="nested too deeply"):
        xpath.evaluate(source)
    with pytest.raises(xquery.XQueryError, match="nested too deeply"):
        xquery.evaluate(source)


def test_calls_nest_200_deep():
    assert xquery.evaluate(
        "declare function local:f($n) "
        "{ if ($n = 0) then 0 else 1 + local:f($n - 1) }; local:f(200)"
    ) == [200]
    s = sheet(
        """<xsl:template name="xsl:initial-template">
             <a><xsl:call-template name="t"/></a>
           </xsl:template>
           <xsl:template name="t">
             <xsl:param name="n" select="200"/>
             <xsl:if test="$n > 0">x<xsl:call-template name="t">
               <xsl:with-param name="n" select="$n - 1"/>
             </xsl:call-template></xsl:if>
           </xsl:template>"""
    )
    text = s.transform().document.toxml()
    assert text.count("x") == 200


# XQuery


def test_xquery_arguments():
    query = xquery.XQuery(
        "import module namespace m = 'urn:m'; "
        "declare variable $n external; m:twice($n)",
        modules={
            "urn:m": "module namespace m = 'urn:m'; "
            "declare function m:twice($n) { 2 * $n };"
        },
    )
    assert query.evaluate(variables={"n": 4}) == [8]
    with pytest.raises(xquery.XQueryError):
        query.evaluate()
    doc = dom.parseString("<a xmlns='urn:a'/>")
    assert len(xquery.evaluate("/p:a", doc, {"p": "urn:a"})) == 1
    assert xquery.XQuery("<a>{1+1}</a>").serialize().endswith("<a>2</a>")


# XSLT


def test_transform():
    s = sheet(
        """<xsl:param name="p" select="'none'"/>
           <xsl:template match="/"><out p="{$p}"><xsl:copy-of select="*"/></out>
           </xsl:template>"""
    )
    doc = dom.parseString("<n:a xmlns:n='urn:n'/>")
    before = doc.toxml()
    result = s.transform(doc, {"p": 7})
    assert result.document.toxml() == (
        '<out p="7"><n:a xmlns:n="urn:n"/></out>'
    )
    assert result.value[0].isSameNode(result.document)
    assert (result.secondary, result.messages) == ({}, [])
    assert doc.toxml() == before
    # The result is a document like any other.
    assert xpath.evaluate("/out/@p/string()", result.document) == ["7"]
    again = dom.parseString(result.document.toexi(preserve=["prefixes"]))
    assert again.toxml() == result.document.toxml()


def test_transform_text_and_other_results():
    s = sheet(
        """<xsl:output method="text"/>
           <xsl:template match="/">
             <xsl:message>hey</xsl:message>
             <xsl:text>a &lt; b</xsl:text>
             <xsl:result-document href="x.html" method="html"><p><br/></p>
             </xsl:result-document>
           </xsl:template>"""
    )
    result = s.transform(dom.parseString("<a/>"))
    assert str(result) == "a < b"
    assert result.messages == ["hey"]
    assert list(result.secondary) == ["x.html"]
    assert "<br>" in str(result.secondary["x.html"])
    assert result.secondary["x.html"].document.documentElement.tagName == "p"


def test_transform_to_nothing():
    result = sheet('<xsl:template match="/"/>').transform(dom.parseString("<a/>"))
    assert result.document.documentElement is None
    assert result.document.childNodes.length == 0


@pytest.mark.parametrize("body", ["just text", "<a/>x", "<a/><b/>"])
def test_results_a_dom_document_cannot_hold(body):
    s = sheet(f'<xsl:template match="/">{body}</xsl:template>')
    result = s.transform(dom.parseString("<a/>"))
    assert str(result).endswith(body)
    assert result.document is None
    with pytest.raises(xslt.XSLTError, match="cannot hold"):
        result.value
    # Twice in one result: the second must not be half a copy.
    with pytest.raises(xquery.XQueryError, match="cannot hold"):
        xquery.evaluate("let $d := document { <a/>, 'x' } return ($d, $d)")


def test_transform_without_a_tree():
    s = sheet(
        """<xsl:output method="json" build-tree="no"/>
           <xsl:template name="xsl:initial-template">
             <xsl:sequence select="map { 'a': 1 }"/>
           </xsl:template>"""
    )
    result = s.transform()
    assert result.document is None
    assert result.value == [{"a": 1}]
    assert str(result) == '{"a":1}'


def test_transform_modes_templates_and_nodes():
    s = sheet(
        """<xsl:template match="b" mode="m"><m/></xsl:template>
           <xsl:template name="t"><t/></xsl:template>"""
    )
    doc = dom.parseString("<a><b/></a>")
    b = doc.documentElement.firstChild
    assert s.transform(b, mode="m").document.toxml() == "<m/>"
    assert s.transform(template="t").document.toxml() == "<t/>"
    with pytest.raises(xslt.XSLTError):
        s.transform(doc, template="missing")
    with pytest.raises(TypeError):
        s.transform("<a/>")


def test_stylesheet_modules():
    lib = f"""<xsl:stylesheet {XSL}>
        <xsl:include href="more.xsl"/></xsl:stylesheet>"""
    more = dom.parseString(
        f'<xsl:stylesheet {XSL}><xsl:template match="/"><ok/>'
        "</xsl:template></xsl:stylesheet>"
    )
    modules = {"lib/a.xsl": lib, "lib/more.xsl": more.toexi()}
    s = sheet('<xsl:import href="lib/a.xsl"/>', modules=modules)
    assert s.transform(dom.parseString("<a/>")).document.toxml() == "<ok/>"
    absolute = {"http://x/lib.xsl": more}
    s = sheet('<xsl:import href="http://x/lib.xsl"/>', modules=absolute)
    assert s.transform(dom.parseString("<a/>")).document.toxml() == "<ok/>"
    with pytest.raises(xslt.XSLTError):
        sheet('<xsl:import href="missing.xsl"/>')


@pytest.mark.parametrize("href, uri", [
    ("b.xsl", "http://x/lib/b.xsl"),
    ("./c/b.xsl", "http://x/lib/c/b.xsl"),
    ("../b.xsl", "http://x/b.xsl"),
    ("../../../b.xsl", "http://x/b.xsl"),
    ("/b.xsl", "http://x/b.xsl"),
    ("http://y/b.xsl", "http://y/b.xsl"),
])
def test_module_uris_are_relative_to_the_base(href, uri):
    module = f"""<xsl:stylesheet {XSL}>
        <xsl:template match="/"><ok/></xsl:template></xsl:stylesheet>"""
    s = sheet(f'<xsl:import href="{href}"/>', modules={uri: module},
              base_uri="http://x/lib/a.xsl?q#f")
    assert s.transform(dom.parseString("<a/>")).document.toxml() == "<ok/>"


def test_static_params_and_documents():
    s = sheet(
        """<xsl:param name="debug" static="yes" select="false()"/>
           <xsl:template match="/"><o xsl:use-when="$debug">
             <xsl:value-of select="doc('urn:d')/d"/></o></xsl:template>""",
        static_params={"debug": True},
    )
    result = s.transform(dom.parseString("<a/>"), documents={"urn:d": "<d>5</d>"})
    assert result.document.documentElement.firstChild.data.strip() == "5"


def test_schema_informed_exi_as_input():
    xsd = """<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
      <xs:element name="t"><xs:complexType><xs:sequence>
        <xs:element name="v" type="xs:int" maxOccurs="unbounded"/>
      </xs:sequence></xs:complexType></xs:element></xs:schema>"""
    doc = dom.parseString("<t><v>007</v><v>8</v></t>", schema=xsd)
    again = dom.parseString(doc.toexi(schema=xsd), schema=xsd)
    assert xpath.evaluate("sum(/t/v)", again) == [15.0]
    assert xpath.evaluate("/t/v/string()", again) == ["7", "8"]


def test_xquery_import_schema():
    xsd = """<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"
                        targetNamespace="urn:item"
                        elementFormDefault="qualified">
      <xs:element name="item" type="xs:integer"/>
    </xs:schema>"""
    q = xquery.XQuery(
        """import schema namespace i = 'urn:item' at 'item.xsd';
           data(validate { <i:item>42</i:item> })""",
        schemas={"item.xsd": xsd},
    )
    assert q.evaluate() == [42]


def test_static_typing():
    doc = dom.parseString("<a/>")
    assert xpath.XPath("()/a").evaluate(doc) == []
    with pytest.raises(xpath.XPathError) as e:
        xpath.XPath("()/a", static_typing=True).evaluate(doc)
    assert e.value.code == "XPST0005"

    assert xquery.XQuery("()/a").evaluate(doc) == []
    with pytest.raises(xquery.XQueryError) as e:
        xquery.XQuery("()/a", static_typing=True)
    assert e.value.code == "XPST0005"


def test_expath_binary_works_and_file_stays_sandboxed(tmp_path):
    ns = {"bin": "http://expath.org/ns/binary"}
    assert xpath.evaluate("bin:hex('00FF')", namespaces=ns) == [b"\x00\xff"]
    secret = tmp_path / "secret.txt"
    secret.write_text("nope")
    with pytest.raises(xpath.XPathError):
        xpath.evaluate(
            f"file:read-text('{secret}')",
            namespaces={"file": "http://expath.org/ns/file"},
        )


def test_text_names_an_encoding_that_does_not_count():
    # A str is text: what it declares was true of its bytes.
    text = '<?xml version="1.0" encoding="iso-8859-1"?><d>\xe9</d>'
    documents = {"urn:s": text, "urn:b": text.encode("latin-1")}
    assert xpath.evaluate(
        "string(doc('urn:s')), string(doc('urn:b'))", documents=documents
    ) == ["\xe9", "\xe9"]
    declaration = '<?xml version="1.0" encoding="iso-8859-1"?>'
    s = xslt.Stylesheet(
        f"""{declaration}<xsl:stylesheet {XSL}><xsl:template name="t"
        ><o>\xe9</o></xsl:template></xsl:stylesheet>"""
    )
    assert s.transform(template="t").document.toxml() == "<o>\xe9</o>"


ITEM_XSD = """<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"
    targetNamespace="urn:item"><xs:element name="item" type="xs:integer"/>
    </xs:schema>"""


def item_query(value):
    return ("import schema namespace i = 'urn:item'; "
            f"data(validate {{ <i:item>{value}</i:item> }})")


@pytest.mark.parametrize("xsd", [ITEM_XSD, ITEM_XSD.encode()])
def test_schemas_by_namespace(xsd):
    schemas = {"urn:other": "<unused/>", "urn:item": xsd}
    assert xquery.XQuery(item_query(42), schemas=schemas).evaluate() == [42]
    invalid = xquery.XQuery(item_query("x"), schemas=schemas)
    with pytest.raises(xquery.XQueryError) as e:
        invalid.evaluate()
    assert e.value.code == "XQDY0027"


def test_schemas_that_cannot_be_used():
    for schemas in (None, {}, {"urn:item": "<not-a-schema/>"}):
        with pytest.raises(xquery.XQueryError) as e:
            xquery.XQuery(item_query(42), schemas=schemas)
        assert e.value.code == "XQST0059"
    for schemas in (5, {"urn:item": 5}):
        with pytest.raises(TypeError):
            xquery.XQuery(item_query(42), schemas=schemas)


def test_xquery_options():
    q = xquery.XQuery("/p:a/x, static-base-uri(), doc('b.xml')/b",
                      namespaces={"p": "urn:a"},
                      base_uri="http://example.com/a.xq")
    doc = dom.parseString("<p:a xmlns:p='urn:a'><x/></p:a>")
    x, base, b = q.evaluate(
        doc, documents={"http://example.com/b.xml": "<b/>"})
    assert x == doc.documentElement.firstChild
    assert base == "http://example.com/a.xq"
    assert b.tagName == "b"
    many = xquery.XQuery("1 to 50")
    assert len(many.evaluate(max_items=None)) == 50
    with pytest.raises(xquery.XQueryError):
        many.evaluate(max_items=10)


def test_xquery_serialize_arguments():
    q = xquery.XQuery("declare variable $v external; "
                      "<o>{$v, string(/a), string(doc('urn:d'))}</o>")
    text = q.serialize(dom.parseString("<a>b</a>"), {"v": 1},
                       {"urn:d": "<d>c</d>"})
    assert text.endswith("<o>1 b c</o>")
    count = xquery.XQuery("count(for $i in 1 to 50 return $i)")
    assert count.serialize(max_items=None).endswith("50")
    with pytest.raises(xquery.XQueryError):
        count.serialize(max_items=10)


@pytest.mark.parametrize("query, code", [
    ("error()", "FOER0000"),
    ("function($x) { $x }", "SENR0001"),
])
def test_xquery_serialize_errors(query, code):
    with pytest.raises(xquery.XQueryError) as e:
        xquery.XQuery(query).serialize()
    assert e.value.code == code


def test_static_context_arguments():
    for make in (xpath.XPath, xquery.XQuery):
        with pytest.raises(TypeError):
            make("1", namespaces=5)
        with pytest.raises(TypeError):
            make("1", base_uri=5)


def test_use_package():
    # modules may have any names here: a package has its own.
    library = f"""<xsl:package name="urn:lib" package-version="1.0" {XSL}>
        <xsl:template name="t" visibility="public"><ok/></xsl:template>
        </xsl:package>"""
    main = f"""<xsl:package name="urn:main" package-version="1.0" {XSL}>
        <xsl:use-package name="urn:lib"/>
        <xsl:template name="xsl:initial-template" visibility="public">
        <xsl:call-template name="t"/></xsl:template></xsl:package>"""
    other = library.replace("urn:lib", "urn:other").replace("ok", "wrong")
    s = xslt.Stylesheet(main, modules={"a.xsl": other, "b.xsl": library})
    assert s.transform().document.toxml() == "<ok/>"
    with pytest.raises(xslt.XSLTError) as e:
        xslt.Stylesheet(main, modules={"a.xsl": other})
    assert e.value.code == "XTSE3000"


def test_terminate():
    s = sheet("""<xsl:template name="xsl:initial-template">
        <xsl:message terminate="yes">stop here</xsl:message>
        </xsl:template>""")
    with pytest.raises(xslt.XSLTError, match="stop here") as e:
        s.transform()
    assert e.value.code == "XTMM9000"


def test_names_in_a_namespace():
    s = sheet("""<xsl:param name="q:p" xmlns:q="urn:q"/>
        <xsl:template name="q:t" xmlns:q="urn:q">
          <o v="{$q:p}"/></xsl:template>
        <xsl:template match="b" mode="q:m" xmlns:q="urn:q"><m/>
        </xsl:template>""")
    result = s.transform(params={"{urn:q}p": 5}, template="{urn:q}t")
    assert result.document.documentElement.getAttribute("v") == "5"
    b = dom.parseString("<b/>").documentElement
    result = s.transform(b, mode="{urn:q}m")
    assert result.document.documentElement.tagName == "m"
    with pytest.raises(ValueError):
        s.transform(template="{urn:q")


def test_transform_max_items():
    s = sheet("""<xsl:template name="xsl:initial-template"><o>
        <xsl:for-each select="1 to 50"><i/></xsl:for-each></o>
        </xsl:template>""")
    root = s.transform(max_items=None).document.documentElement
    assert len(root.getElementsByTagName("i")) == 50
    with pytest.raises(xslt.XSLTError):
        s.transform(max_items=10)
    with pytest.raises(ValueError):
        s.transform(max_items=-1)


def test_stylesheet_bad_arguments():
    for bad in ({"modules": 5}, {"modules": {"a": 5}}, {"base_uri": 5},
                {"static_params": 5}):
        with pytest.raises(TypeError):
            sheet("", **bad)
    with pytest.raises(TypeError):
        xslt.Stylesheet(5)
