"""EXI through exi.sax and exi.dom."""

import io
import random

import pytest
from exi import dom, sax

XSD = """<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="r"><xs:complexType><xs:sequence>
    <xs:element name="v" type="xs:double" minOccurs="0" maxOccurs="unbounded"/>
    <xs:element name="b" type="xs:base64Binary" minOccurs="0"/>
  </xs:sequence><xs:attribute name="n" type="xs:int"/></xs:complexType>
  </xs:element></xs:schema>"""

CODINGS = ["bit-packed", "byte-aligned", "pre-compression", "compression"]
KEEP = ["comments", "pis", "dtd", "prefixes"]


class Recorder(sax.ContentHandler):
    def __init__(self):
        self.events = []

    def __getattribute__(self, name):
        if name in ("startDocument", "endDocument", "startElement",
                    "endElement", "startElementNS", "endElementNS",
                    "startPrefixMapping", "endPrefixMapping",
                    "processingInstruction", "comment"):
            def record(*args):
                args = [dict(a.items()) if hasattr(a, "items") else a
                        for a in args]
                self.events.append((name, *args))
            return record
        return super().__getattribute__(name)

    def characters(self, text):
        # Where a text is split is up to the parser.
        if self.events[-1][0] == "characters":
            text = self.events.pop()[1] + text
        self.events.append(("characters", text))


def record(data, step=None, namespaces=False, schema=None):
    parser, handler = sax.IncrementalParser(), Recorder()
    parser.setContentHandler(handler)
    parser.setProperty(sax.property_lexical_handler, handler)
    parser.setProperty(sax.property_schema, schema)
    parser.setFeature(sax.feature_namespaces, namespaces)
    step = step or len(data)
    for i in range(0, len(data), step):
        parser.feed(data[i:i + step])
    parser.close()
    return handler.events


def big(n=3000):
    rng = random.Random(1)
    items = "".join(f"<v>{rng.random()}</v>" for _ in range(n))
    return f'<r n="{n}">{items}</r>'


@pytest.mark.parametrize("coding", CODINGS)
@pytest.mark.parametrize("schema", [None, XSD])
def test_dom_reads_large_documents(coding, schema):
    # A reader takes 4096 bytes at a time.
    doc = dom.parseString(big())
    exi = doc.toexi(schema=schema, coding=coding)
    assert len(exi) > 4096
    for again in (dom.parseString(exi, schema=schema),
                  dom.parse(io.BytesIO(exi), schema=schema)):
        values = again.documentElement.childNodes
        assert len(values) == 3000
        assert (float(values[2999].firstChild.data)
                == float(doc.documentElement.lastChild.firstChild.data))


def test_dom_reads_large_xml_with_a_schema():
    doc = dom.parseString(big(), schema=XSD)
    assert len(doc.documentElement.childNodes) == 3000


def test_dom_keeps_what_preserve_names():
    text = ('<!DOCTYPE p:a SYSTEM "a.dtd"><!--1--><p:a xmlns:p="urn:p" '
            'p:x="1"><?pi d?><b/><!--2--></p:a>')
    doc = dom.parseString(text)
    kept = dom.parseString(doc.toexi(preserve=KEEP))
    assert kept.toxml() == doc.toxml()
    assert kept.doctype.systemId == "a.dtd"
    plain = dom.parseString(doc.toexi())
    assert plain.documentElement.namespaceURI == "urn:p"
    assert [n.nodeName for n in plain.documentElement.childNodes] == ["b"]


def test_schema_keeps_comments_and_prefixes():
    text = '<r n="1"><!--c--><v>1.0E0</v><?p d?></r>'
    assert dom.parseString(text, schema=XSD).toxml().count("c--") == 1


def test_bad_arguments():
    doc = dom.parseString("<a/>")
    for bad in ({"coding": "zip"}, {"preserve": ["prefix"]}):
        with pytest.raises(ValueError):
            doc.toexi(**bad)
        with pytest.raises(ValueError):
            sax.EXIGenerator(io.BytesIO(), **bad)
    for bad in ({"schema": 1}, {"preserve": 1}, {"strict": "x"}):
        with pytest.raises(TypeError):
            doc.toexi(**bad)
        with pytest.raises(TypeError):
            sax.EXIGenerator(io.BytesIO(), **bad)
    with pytest.raises(TypeError):
        sax.EXIGenerator(io.StringIO())
    with pytest.raises(TypeError):
        sax.EXIGenerator(None)
    with pytest.raises(TypeError):
        dom.parseString("<a/>", schema=1)


# SAX

TEXT = ('<a xmlns="urn:a" xmlns:p="urn:p" k="v" p:k="w">'
        '\N{SHAVIAN LETTER PEEP}<p:b/><c xmlns="">x</c><!--c--><?pi d?></a>')


@pytest.mark.parametrize("namespaces", [False, True])
@pytest.mark.parametrize("step", [None, 1, 7])
def test_sax_reads_the_same_from_xml_and_exi(namespaces, step):
    exi = dom.parseString(TEXT).toexi(preserve=KEEP)
    want = record(TEXT.encode(), None, namespaces)
    assert record(exi, step, namespaces) == want
    cookie = b"$EXI" + exi
    assert record(cookie, step, namespaces) == want


@pytest.mark.parametrize("namespaces", [False, True])
def test_sax_declares_what_exi_left_out(namespaces):
    # Without prefixes in the stream, names must still be complete.
    exi = dom.parseString(TEXT).toexi()
    buf = io.StringIO()
    parser = sax.make_parser()
    parser.setFeature(sax.feature_namespaces, namespaces)
    parser.setContentHandler(sax.XMLGenerator(buf, "utf-8"))
    parser.parse(io.BytesIO(exi))
    names = []
    for source in (TEXT, buf.getvalue()):
        doc = dom.parseString(source)
        all_ = doc.getElementsByTagNameNS("*", "*") or [
            doc.documentElement, *doc.documentElement.childNodes]
        names.append([(e.namespaceURI, e.localName) for e in all_
                      if e.nodeType == dom.ELEMENT_NODE])
        root = doc.documentElement
        assert root.getAttributeNS("urn:p", "k") == "w"
        assert root.getAttribute("k") == "v"
    assert names[0] == names[1]


def test_sax_events_are_balanced():
    exi = dom.parseString(TEXT).toexi()
    events = record(exi, None, True)
    started = [e[1] for e in events if e[0] == "startPrefixMapping"]
    ended = [e[1] for e in events if e[0] == "endPrefixMapping"]
    assert sorted(started) == sorted(ended)
    opened = [e[1:3] for e in events if e[0] == "startElementNS"]
    closed = [e[1:3] for e in events if e[0] == "endElementNS"]
    assert sorted(opened, key=repr) == sorted(closed, key=repr)


def test_sax_long_binary_value():
    # A value used to be lost when its text was over 256 bytes.
    data = "QUJD" * 500
    text = f"<r><b>{data}</b></r>"
    exi = dom.parseString(text).toexi(schema=XSD)
    assert len(exi) < 1600
    assert ("characters", data) in record(exi, schema=XSD)
    assert ("characters", data) in record(exi, 1, schema=XSD)


def test_sax_schema_argument():
    exi = dom.parseString("<r n='5'/>").toexi(schema=XSD, strict=True)
    h = Recorder()
    sax.parseString(exi, h, schema=XSD)
    assert ("startElement", "r", {"n": "5"}) in h.events
    h = Recorder()
    sax.parse(io.BytesIO(exi), h, schema=XSD.encode())
    assert ("startElement", "r", {"n": "5"}) in h.events
    with pytest.raises(sax.SAXParseException):
        sax.parseString(exi, h, schema="<bad/>")


def test_sax_xsi_type_keeps_its_namespace():
    xsi = "http://www.w3.org/2001/XMLSchema-instance"
    text = (f'<r xmlns:xsi="{xsi}" xmlns:q="http://www.w3.org/2001/XMLSchema"'
            ' xsi:type="q:string">x</r>')
    out = io.BytesIO()
    sax.parseString(text, sax.EXIGenerator(out))
    [start] = [e for e in record(out.getvalue()) if e[0] == "startElement"]
    value = next(v for k, v in start[2].items() if k.endswith(":type"))
    prefix, local = value.split(":")
    assert local == "string"
    assert start[2]["xmlns:" + prefix] == "http://www.w3.org/2001/XMLSchema"


@pytest.mark.parametrize("bad", [b"<a>", b"<a", b"", b"$EX", b"\x80", b"\x80A"])
def test_sax_truncated_input_is_an_error(bad):
    with pytest.raises(sax.SAXParseException) as e:
        sax.parseString(bad, sax.ContentHandler())
    if bad[:1] == b"\x80":
        assert e.value.getLineNumber() == -1


def test_sax_error_handler_hears_an_error_once():
    class Errors(sax.ErrorHandler):
        count = 0

        def fatalError(self, e):
            self.count += 1

    errors = Errors()
    parser = sax.IncrementalParser()
    parser.setErrorHandler(errors)
    for data in (b"<a></b>", b"<c/>", b"more"):
        parser.feed(data)
    parser.close()
    assert errors.count == 1


@pytest.mark.parametrize("coding", CODINGS)
@pytest.mark.parametrize("namespaces", [False, True])
def test_generator_writes_what_it_is_told(coding, namespaces):
    out = io.BytesIO()
    generator = sax.EXIGenerator(out, coding=coding, preserve=KEEP)
    parser = sax.make_parser()
    parser.setFeature(sax.feature_namespaces, namespaces)
    parser.setProperty(sax.property_lexical_handler, generator)
    parser.setContentHandler(generator)
    parser.parse(io.BytesIO(TEXT.encode()))
    assert dom.parseString(out.getvalue()).toxml() == (
        dom.parseString(TEXT).toxml())


def test_generator_large_documents_and_schemas():
    for schema in (None, XSD):
        out = io.BytesIO()
        sax.parseString(big(), sax.EXIGenerator(out, schema=schema))
        want = dom.parseString(big()).toexi(schema=schema)
        assert out.getvalue() == want


def test_generator_errors():
    out = io.BytesIO()
    g = sax.EXIGenerator(out)
    with pytest.raises(sax.SAXException):
        g.startElement("p:a", {})
    g = sax.EXIGenerator(out, schema=XSD, strict=True)
    with pytest.raises(sax.SAXException):
        g.startElement("r", {})
        g.startElement("other", {})
        g.endElement("other")
        g.endElement("r")
        g.endDocument()

    class Full:
        def write(self, data):
            raise OSError("disk full")

    for make in (sax.EXIGenerator, sax.XMLGenerator):
        g = make(Full())
        with pytest.raises(OSError, match="disk full"):
            g.startElement("a", {})
            g.endElement("a")
            g.endDocument()


def test_filter_reads_exi():
    exi = dom.parseString("<a><b/></a>").toexi()
    f, h = sax.XMLFilterBase(sax.make_parser()), Recorder()
    f.setContentHandler(h)
    f.parse(io.BytesIO(exi))
    assert [e[1] for e in h.events if e[0] == "startElement"] == ["a", "b"]


@pytest.mark.parametrize("namespaces", [False, True])
def test_xml_generator_writes_prefixes(namespaces):
    # The default mode used to refuse every name with a prefix.
    buf = io.StringIO()
    parser = sax.make_parser()
    parser.setFeature(sax.feature_namespaces, namespaces)
    parser.setContentHandler(sax.XMLGenerator(buf, "utf-8"))
    parser.parse(io.BytesIO(TEXT.encode()))
    written = dom.parseString(buf.getvalue())
    want = dom.parseString(TEXT.replace("<!--c-->", ""))
    assert written.toxml() == want.toxml()


@pytest.mark.parametrize("data", [b"<a><b/></a>",
                                  dom.parseString("<a><b/></a>").toexi()])
def test_handler_uses_its_parser(data):
    parser, refused = sax.IncrementalParser(), []

    class First(sax.ContentHandler):
        def startElement(self, name, attrs):
            for call in (parser.close, parser.reset,
                         lambda: parser.feed(b"<x/>"),
                         lambda: parser.parse(io.BytesIO(b"<x/>"))):
                with pytest.raises(sax.SAXException, match="handler"):
                    call()
                refused.append(name)
            parser.setContentHandler(second)

    second = Recorder()
    parser.setContentHandler(First())
    parser.feed(data)
    parser.close()
    # The first handler saw one element, the second one the rest.
    assert refused == ["a"] * 4
    assert [e[:2] for e in second.events if "Element" in e[0]] == [
        ("startElement", "b"), ("endElement", "b"), ("endElement", "a")]


def test_parser_after_an_error():
    parser = sax.IncrementalParser()
    with pytest.raises(sax.SAXParseException):
        parser.feed(b"<a></b>")
    with pytest.raises(sax.SAXException, match="reset"):
        parser.feed(b"<c/>")
    parser.reset()
    parser.feed(b"<c/>")
    parser.close()


@pytest.mark.parametrize("make", [sax.EXIGenerator, sax.XMLGenerator])
def test_write_cannot_use_its_generator(make):
    class Loop:
        def write(self, data):
            generator.startElement("b", {})

    generator = make(Loop())
    with pytest.raises(sax.SAXException, match="write"):
        generator.startElement("a", {})
        generator.endElement("a")
        generator.endDocument()


@pytest.mark.parametrize("coding", CODINGS)
@pytest.mark.parametrize("size", [1, 3, 700])
def test_input_after_a_document_is_an_error(coding, size):
    text = "<m>" + "".join(f"<i>{i}</i>" for i in range(size)) + "</m>"
    message = dom.parseString(text).toexi(coding=coding)
    assert dom.parseString(message).toxml() == text
    for rest in (message, b"\0", b"junk" * 3000):
        with pytest.raises(dom.DOMException, match="input after the end"):
            dom.parseString(message + rest)
        for step in (7, 100, len(message), 100_000):
            data = message + rest
            parser = sax.IncrementalParser()
            with pytest.raises(sax.SAXParseException, match="after the end"):
                for i in range(0, len(data), step):
                    parser.feed(data[i:i + step])
                parser.close()
            # reset() makes the parser ready for the next document.
            parser.reset()
            parser.feed(message)
            parser.close()
