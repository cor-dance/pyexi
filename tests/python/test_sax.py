"""Integration tests for exi.sax."""

import io
import sys
import pytest
import exi.dom
import exi.sax as sax


def test_exceptions_hierarchy_and_methods():
    assert issubclass(sax.SAXParseException, sax.SAXException)
    assert issubclass(sax.SAXNotRecognizedException, sax.SAXException)
    assert issubclass(sax.SAXNotSupportedException, sax.SAXException)
    assert issubclass(sax.SAXReaderNotAvailable, sax.SAXNotSupportedException)

    inner = ValueError("bad value")
    e = sax.SAXException("wrapper", inner)
    assert e.getMessage() == "wrapper"
    assert e.getException() is inner
    assert str(e) == "wrapper"

    loc = sax.Locator()
    pe = sax.SAXParseException("syntax", None, loc)
    assert pe.getMessage() == "syntax"
    assert str(pe) == "syntax"
    assert pe.getLineNumber() == -1
    assert pe.getColumnNumber() == -1
    assert pe.getPublicId() is None
    assert pe.getSystemId() is None


def test_attribute_count():
    attrs = sax.AttributesImpl({"id": "1", "class": "book"})
    assert len(attrs) == attrs.getLength() == 2
    assert len(sax.AttributesImpl({})) == 0


def test_parse_string_events():
    class Recorder(sax.ContentHandler):
        def __init__(self):
            self.events = []
            self.locator = None

        def setDocumentLocator(self, locator):
            self.locator = locator

        def startDocument(self):
            self.events.append("startDocument")

        def endDocument(self):
            self.events.append("endDocument")

        def startElement(self, name, attrs):
            self.events.append(("startElement", name, dict(attrs.items())))

        def endElement(self, name):
            self.events.append(("endElement", name))

        def characters(self, content):
            self.events.append(("characters", content))

        def processingInstruction(self, target, data):
            self.events.append(("pi", target, data))

    h = Recorder()
    sax.parseString('<?pi data?><doc id="1">hello <b>world</b></doc>', h)
    assert h.locator is not None
    assert h.events == [
        "startDocument",
        ("pi", "pi", "data"),
        ("startElement", "doc", {"id": "1"}),
        ("characters", "hello "),
        ("startElement", "b", {}),
        ("characters", "world"),
        ("endElement", "b"),
        ("endElement", "doc"),
        "endDocument",
    ]


def test_namespace_mode():
    class NSRecorder(sax.ContentHandler):
        def __init__(self):
            self.events = []

        def startPrefixMapping(self, prefix, uri):
            self.events.append(("startNS", prefix, uri))

        def endPrefixMapping(self, prefix):
            self.events.append(("endNS", prefix))

        def startElementNS(self, name, qname, attrs):
            self.events.append(("start", name, qname, dict(attrs.items()), list(attrs.getQNames())))

        def endElementNS(self, name, qname):
            self.events.append(("end", name, qname))

    parser = sax.make_parser()
    parser.setFeature(sax.feature_namespaces, True)
    h = NSRecorder()
    parser.setContentHandler(h)
    parser.parse(io.BytesIO(b'<p:root xmlns:p="urn:test" p:k="v"><child/></p:root>'))

    assert h.events == [
        ("startNS", "p", "urn:test"),
        ("start", ("urn:test", "root"), "p:root", {("urn:test", "k"): "v"}, ["p:k"]),
        ("start", (None, "child"), "child", {}, []),
        ("end", (None, "child"), "child"),
        ("end", ("urn:test", "root"), "p:root"),
        ("endNS", "p"),
    ]


def test_lexical_handler_comments_and_dtd():
    class Lex(sax.LexicalHandler):
        def __init__(self):
            self.items = []

        def comment(self, content):
            self.items.append(("comment", content))

        def startDTD(self, name, publicId, systemId):
            self.items.append(("startDTD", name, publicId, systemId))

        def endDTD(self):
            self.items.append("endDTD")

    parser = sax.make_parser()
    lex = Lex()
    parser.setProperty(sax.property_lexical_handler, lex)
    parser.parse(io.StringIO('<!DOCTYPE root><!-- hello --><root><!-- inner --></root>'))
    assert lex.items == [
        ("startDTD", "root", None, None),
        "endDTD",
        ("comment", " hello "),
        ("comment", " inner "),
    ]


def test_error_handler_and_parse_error():
    with pytest.raises(sax.SAXParseException) as exc_info:
        sax.parseString("<root><unclosed></root>", sax.ContentHandler())
    assert exc_info.value.getLineNumber() >= 1
    assert exc_info.value.getColumnNumber() >= 1

    captured = []

    class CustomEH(sax.ErrorHandler):
        def fatalError(self, exception):
            captured.append(exception)

    sax.parseString("<bad", sax.ContentHandler(), CustomEH())
    assert len(captured) == 1
    assert isinstance(captured[0], sax.SAXParseException)


def test_features_and_properties_errors():
    parser = sax.make_parser()
    with pytest.raises(sax.SAXNotRecognizedException):
        parser.getFeature("http://example.com/no-such-feature")
    with pytest.raises(sax.SAXNotSupportedException):
        parser.setFeature(sax.feature_validation, True)
    with pytest.raises(sax.SAXNotRecognizedException):
        parser.getProperty("http://example.com/no-such-prop")


def test_incremental_parser():
    class Collector(sax.ContentHandler):
        def __init__(self):
            self.items = []

        def startElement(self, name, attrs):
            self.items.append(("+", name))

        def characters(self, content):
            self.items.append(("=", content))

        def endElement(self, name):
            self.items.append(("-", name))

    p = sax.IncrementalParser()
    h = Collector()
    p.setContentHandler(h)
    p.feed(b"<stream><msg>")
    p.feed("héllo")
    p.feed(b"</msg></stream>")
    p.close()
    assert h.items == [("+", "stream"), ("+", "msg"), ("=", "héllo"), ("-", "msg"), ("-", "stream")]

    # Reuse after reset
    h.items.clear()
    p.reset()
    p.feed("<ok/>")
    p.close()
    assert h.items == [("+", "ok"), ("-", "ok")]


def test_xml_generator_roundtrip_and_bytes_io():
    buf = io.BytesIO()
    gen = sax.XMLGenerator(buf, encoding="utf-8", short_empty_elements=True)
    sax.parseString('<catalog><book id="1">A &amp; B</book><empty/></catalog>', gen)
    assert buf.getvalue() == (
        b'<?xml version="1.0" encoding="utf-8"?>\n'
        b'<catalog><book id="1">A &amp; B</book><empty/></catalog>'
    )


def test_xml_generator_emits_each_mapping_once():
    buf = io.StringIO()
    gen = sax.XMLGenerator(buf, encoding="utf-8", short_empty_elements=True)
    gen.startDocument()
    gen.startPrefixMapping("p", "urn:p")
    gen.startElement("root", sax.AttributesImpl({}))
    gen.startPrefixMapping("q", "urn:q")
    name = ("urn:q", "child")
    gen.startElementNS(name, "q:child", sax.AttributesNSImpl({}, {}))
    gen.endElementNS(name, "q:child")
    gen.endPrefixMapping("q")
    gen.endElement("root")
    gen.endPrefixMapping("p")
    gen.endDocument()
    assert buf.getvalue().endswith(
        '<root xmlns:p="urn:p"><q:child xmlns:q="urn:q"/></root>'
    )


def test_xml_filter_base_pipeline():
    class RenameFilter(sax.XMLFilterBase):
        def startElement(self, name, attrs):
            super().startElement(name.upper(), attrs)

        def endElement(self, name):
            super().endElement(name.upper())

        def characters(self, content):
            super().characters(content.strip())

    out = io.StringIO()
    flt = RenameFilter(sax.make_parser())
    flt.setContentHandler(sax.XMLGenerator(out, encoding="utf-8"))
    flt.parse(io.StringIO('<doc><item id="1">  ok  </item></doc>'))
    assert out.getvalue() == '<?xml version="1.0" encoding="utf-8"?>\n<DOC><ITEM id="1">ok</ITEM></DOC>'


def test_input_source_and_saxutils():
    src = sax.prepare_input_source(io.BytesIO(b"<a/>"))
    assert isinstance(src, sax.InputSource)
    buf = io.StringIO()
    sax.parse(src, sax.XMLGenerator(buf, encoding="utf-8"))
    assert buf.getvalue() == '<?xml version="1.0" encoding="utf-8"?>\n<a/>'

    assert sax.escape("1 < 2 & 3 > 0") == "1 &lt; 2 &amp; 3 &gt; 0"
    assert sax.unescape("1 &lt; 2 &amp; 3 &gt; 0") == "1 < 2 & 3 > 0"
    assert sax.quoteattr('a "b"') == "'a \"b\"'"


@pytest.mark.parametrize("attrs", [None, "x", 1, object()])
def test_generator_refuses_attributes_that_are_not_a_dict(attrs):
    out = io.StringIO()
    gen = sax.XMLGenerator(out)
    with pytest.raises(TypeError):
        gen.startElement("a", attrs)
    with pytest.raises(TypeError):
        gen.startElementNS((None, "a"), "a", attrs)
    assert out.getvalue() == ""


def test_generator_takes_a_plain_dict():
    out = io.StringIO()
    gen = sax.XMLGenerator(out)
    gen.startElement("a", {"x": "1"})
    gen.startElementNS(("urn:b", "b"), "b", {(None, "y"): "2"})
    gen.endElementNS(("urn:b", "b"), "b")
    gen.endElement("a")
    gen.endDocument()
    root = exi.dom.parseString(out.getvalue()).documentElement
    assert root.getAttribute("x") == "1"
    assert root.firstChild.namespaceURI == "urn:b"
    assert root.firstChild.getAttribute("y") == "2"


def test_parse_exception_raises_what_the_locator_raises():
    with pytest.raises(AttributeError):
        sax.SAXParseException("msg", None, object())


def test_parse_exception_holds_its_own_references():
    class Locator(sax.Locator):
        def getSystemId(self):
            return system_id

    system_id = "".join(["doc", "ument"])
    before = sys.getrefcount(system_id)
    errors = [sax.SAXParseException("m", None, Locator()) for _ in range(9)]
    assert sys.getrefcount(system_id) == before + 9
    del errors
    assert sys.getrefcount(system_id) == before


class Text(sax.ContentHandler):
    def __init__(self):
        self.text = ""

    def characters(self, content):
        self.text += content


def generated(encoding=None, text="\xe9 \u20ac"):
    out = io.BytesIO()
    args = [] if encoding is None else [encoding]
    sax.parseString(f"<a>{text}</a>", sax.XMLGenerator(out, *args))
    return out.getvalue()


@pytest.mark.parametrize("encoding, octets", [
    (None, b"\xe9 &#8364;"),
    ("iso-8859-1", b"\xe9 &#8364;"),
    ("cp1252", b"\xe9 \x80"),
    ("us-ascii", b"&#233; &#8364;"),
    ("UTF-8", b"\xc3\xa9 \xe2\x82\xac"),
])
def test_generator_writes_the_encoding_it_declares(encoding, octets):
    # It used to write UTF-8 whatever the declaration said.
    out = generated(encoding)
    name = (encoding or "iso-8859-1").encode()
    assert out == (b'<?xml version="1.0" encoding="' + name + b'"?>\n<a>'
                   + octets + b"</a>")


@pytest.mark.parametrize("encoding", [None, "cp1252", "utf-8", "utf-16"])
def test_generator_output_reads_back(encoding):
    out = generated(encoding)
    assert exi.dom.parseString(out).documentElement.firstChild.data == (
        "\xe9 \u20ac")
    handler = Text()
    sax.parseString(out, handler)
    assert handler.text == "\xe9 \u20ac"


def test_generator_ends_a_stateful_encoding():
    # The last bytes come from the encoder, at endDocument().
    out = generated("iso-2022-jp", "\u3042")
    assert out.decode("iso-2022-jp").endswith("<a>\u3042</a>")
    out = io.BytesIO()
    generator = sax.XMLGenerator(out, "iso-2022-jp")
    generator.startElement("a", {})
    generator.characters("\u3042")
    generator.endElement("a")
    generator.endDocument()
    assert out.getvalue() == "<a>\u3042</a>".encode("iso-2022-jp")


def test_generator_refuses_an_unknown_encoding():
    with pytest.raises(LookupError):
        sax.XMLGenerator(io.BytesIO(), "no-such-encoding")


@pytest.mark.parametrize("encoding", ["iso-8859-1", "utf-16", "koi8-r"])
def test_str_input_is_text_whatever_it_declares(encoding):
    # The text was decoded a second time, from the declared encoding.
    text = f'<?xml version="1.0" encoding="{encoding}"?><a>\u0434</a>'
    source = sax.InputSource()
    source.setCharacterStream(io.StringIO(text))
    source.setEncoding("us-ascii")
    for parse in (lambda h: sax.parseString(text, h),
                  lambda h: sax.parse(io.StringIO(text), h),
                  lambda h: sax.parse(source, h)):
        handler = Text()
        parse(handler)
        assert handler.text == "\u0434"


def encoded_source(data, encoding, path=None):
    source = sax.InputSource(path)
    if path is None:
        source.setByteStream(io.BytesIO(data))
    source.setEncoding(encoding)
    return source


@pytest.mark.parametrize("encoding", ["iso-8859-5", "koi8-r", "utf-8",
                                      "utf-16", "utf-16-le", "shift_jis"])
@pytest.mark.parametrize("declared", ["", '<?xml version="1.0"?>',
                                      '<?xml version="1.0" '
                                      'encoding="iso-8859-1"?>'])
def test_input_source_encoding(encoding, declared, tmp_path):
    # The encoding was kept, but never used. It goes before a declaration.
    data = f"{declared}<a>\u0434</a>".encode(encoding)
    path = tmp_path / "a.xml"
    path.write_bytes(data)
    for source in (encoded_source(data, encoding),
                   encoded_source(data, encoding, str(path))):
        handler = Text()
        sax.parse(source, handler)
        assert handler.text == "\u0434"


@pytest.mark.parametrize("step", [1, 2, 3, 100])
def test_property_encoding(step):
    data = "<a>\u3042\u3044</a>".encode("shift_jis")
    parser, handler = sax.IncrementalParser(), Text()
    parser.setContentHandler(handler)
    parser.setProperty(sax.property_encoding, "shift_jis")
    for i in range(0, len(data), step):
        parser.feed(data[i:i + step])
    parser.close()
    assert handler.text == "\u3042\u3044"
    # What the source says goes first, for that source only.
    handler.text = ""
    parser.parse(encoded_source("<a>\u0434</a>".encode("koi8-r"), "koi8-r"))
    parser.parse(io.BytesIO(data))
    assert handler.text == "\u0434\u3042\u3044"


def test_encoding_does_not_touch_exi_or_str():
    parser, handler = sax.IncrementalParser(), Text()
    parser.setContentHandler(handler)
    parser.setProperty(sax.property_encoding, "iso-8859-1")
    parser.feed(exi.dom.parseString("<a>\u0434</a>").toexi())
    parser.close()
    for data in ("<a>\u0434", b"\xe9", "</a>"):
        parser.feed(data)
    parser.close()
    assert handler.text == "\u0434\u0434\xe9"


@pytest.mark.parametrize("data, encoding", [
    (b"<a>\xff</a>", "us-ascii"),
    (b"<a/>\x82", "shift_jis"),
])
def test_input_that_is_not_in_its_encoding(data, encoding):
    with pytest.raises(sax.SAXParseException, match="encoding"):
        sax.parse(encoded_source(data, encoding), sax.ContentHandler())

    class Errors(sax.ErrorHandler):
        seen = []

        def fatalError(self, e):
            self.seen.append(e)

    errors = Errors()
    sax.parse(encoded_source(data, encoding), sax.ContentHandler(), errors)
    assert len(errors.seen) == 1


def test_unknown_input_encoding():
    with pytest.raises(LookupError):
        sax.parse(encoded_source(b"<a/>", "no-such-encoding"),
                  sax.ContentHandler())


def test_filter_reports_a_parse_error():
    # The parent called methods that the filter did not have.
    with pytest.raises(sax.SAXParseException):
        sax.XMLFilterBase(sax.make_parser()).parse(io.BytesIO(b"<a>"))

    class Errors(sax.ErrorHandler):
        def __init__(self):
            self.seen = []

        def fatalError(self, e):
            self.seen.append(e)

    errors = Errors()
    inner = sax.XMLFilterBase(sax.make_parser())
    for flt in (inner, sax.XMLFilterBase(inner)):
        flt.setErrorHandler(errors)
        flt.parse(io.BytesIO(b"<a>"))
    assert len(errors.seen) == 2
    assert all(isinstance(e, sax.SAXParseException) for e in errors.seen)


def test_filter_passes_on_what_its_parent_reports():
    class All(sax.ErrorHandler):
        def __init__(self):
            self.calls = []

        def error(self, e):
            self.calls.append(("error", e))

        def warning(self, e):
            self.calls.append(("warning", e))

        def notationDecl(self, *args):
            self.calls.append(args)

        def unparsedEntityDecl(self, *args):
            self.calls.append(args)

        def resolveEntity(self, public_id, system_id):
            return "resolved:" + system_id

    flt, handler, e = sax.XMLFilterBase(), All(), sax.SAXException("e")
    # Without handlers, it does what the base classes of handlers do.
    flt.warning(e)
    flt.notationDecl("n", None, "s")
    flt.unparsedEntityDecl("u", None, "s", "n")
    assert flt.resolveEntity(None, "s") == "s"
    for report in (flt.error, flt.fatalError):
        with pytest.raises(sax.SAXException) as caught:
            report(e)
        assert caught.value is e
    flt.setErrorHandler(handler)
    flt.setDTDHandler(handler)
    flt.setEntityResolver(handler)
    flt.error(e)
    flt.warning(e)
    flt.notationDecl("n", None, "s")
    flt.unparsedEntityDecl("u", None, "s", "n")
    assert flt.resolveEntity(None, "s") == "resolved:s"
    assert handler.calls == [("error", e), ("warning", e), ("n", None, "s"),
                             ("u", None, "s", "n")]


class Names(sax.ContentHandler):
    def __init__(self):
        self.names, self.locator = [], None

    def setDocumentLocator(self, locator):
        self.locator = locator

    def startElement(self, name, attrs):
        self.names.append(name)

    def skippedEntity(self, name):
        self.names.append("&" + name)


def test_parse_a_file(tmp_path):
    path = str(tmp_path / "\xe9 a.xml")
    with open(path, "wb") as f:
        f.write(b"<a><b/></a>")
    source = sax.prepare_input_source(path)
    source.setPublicId("-//a")
    for given, public_id in ((path, None), (source, "-//a")):
        handler = Names()
        sax.parse(given, handler)
        assert handler.names == ["a", "b"]
        assert handler.locator.getSystemId() == path
        assert handler.locator.getPublicId() == public_id
    with pytest.raises(RuntimeError, match="read file"):
        sax.parse(path + ".missing", Names())


def test_sources_that_cannot_be_read():
    with pytest.raises(ValueError, match="no stream"):
        sax.parse(sax.InputSource(), Names())
    with pytest.raises(TypeError):
        sax.parse(5, Names())

    class Numbers:
        def read(self, size):
            return 5

    with pytest.raises(TypeError, match="str or bytes"):
        sax.parse(Numbers(), Names())
    with pytest.raises(TypeError):
        sax.parseString(5, Names())


def test_skipped_entity():
    handler = Names()
    sax.parseString('<!DOCTYPE a SYSTEM "a.dtd"><a>&x;</a>', handler)
    assert handler.names == ["a", "&x"]


def places(data, feed=None):
    """What the locator says at each event."""
    seen = []

    class Handler(sax.ContentHandler):
        def setDocumentLocator(self, locator):
            self.locator = locator

        def note(self, name):
            seen.append((name, self.locator.getLineNumber(),
                         self.locator.getColumnNumber()))

        def startElement(self, name, attrs):
            self.note(name)

        def endElement(self, name):
            self.note("/" + name)

        def processingInstruction(self, target, data):
            self.note("?" + target)

    if feed is None:
        sax.parseString(data, Handler())
    else:
        parser = sax.IncrementalParser()
        parser.setContentHandler(Handler())
        for i in range(0, len(data), feed):
            parser.feed(data[i:i + feed])
        parser.close()
    return seen


def test_locator_follows_the_events():
    data = '<a>\n<b x="1"\n   xmlns:p="urn:p"/>\n  <?go?>\xe9<c>t</c></a>'
    # Each is where the event ends: the first character after it.
    want = [("a", 1, 4), ("b", 3, 21), ("/b", 3, 21), ("?go", 4, 9),
            ("c", 4, 13), ("/c", 4, 18), ("/a", 4, 22)]
    assert places(data) == places(data.encode()) == want
    assert places(data.encode(), feed=1) == want
    assert places(data.encode(), feed=7) == want


def test_locator_of_exi():
    out = io.BytesIO()
    sax.parseString("<a>\n<b/></a>", sax.EXIGenerator(out))
    assert places(out.getvalue()) == [
        (name, -1, -1) for name in ("a", "b", "/b", "/a")]


@pytest.mark.parametrize("name", [
    "SAXException", "SAXNotRecognizedException", "SAXNotSupportedException",
    "SAXReaderNotAvailable",
])
def test_exceptions_take_keywords(name):
    cause = ValueError("cause")
    for e in (getattr(sax, name)("m", cause),
              getattr(sax, name)("m", exception=cause),
              getattr(sax, name)(msg="m", exception=cause)):
        assert e.getMessage() == str(e) == "m"
        assert e.getException() is cause


FIXED = [sax.feature_validation, sax.feature_external_ges,
         sax.feature_external_pes]


def test_features():
    parser = sax.make_parser()
    for name in (sax.feature_namespaces, sax.feature_namespace_prefixes):
        assert parser.getFeature(name) is False
        parser.setFeature(name, True)
        assert parser.getFeature(name) is True
    for name in FIXED:
        parser.setFeature(name, False)
        assert parser.getFeature(name) is False
        with pytest.raises(sax.SAXNotSupportedException):
            parser.setFeature(name, True)
    parser.setFeature(sax.feature_string_interning, True)
    assert parser.getFeature(sax.feature_string_interning) is True
    with pytest.raises(sax.SAXNotSupportedException):
        parser.setFeature(sax.feature_string_interning, False)
    with pytest.raises(sax.SAXNotRecognizedException):
        parser.setFeature("urn:unknown", True)


def test_properties():
    parser = sax.make_parser()
    lexical = sax.LexicalHandler()
    for name, value in ((sax.property_lexical_handler, lexical),
                        (sax.property_encoding, "koi8-r"),
                        (sax.property_schema, b"<a/>")):
        assert parser.getProperty(name) is None
        parser.setProperty(name, value)
        assert parser.getProperty(name) == value
        parser.setProperty(name, None)
        assert parser.getProperty(name) is None
    for name in (sax.property_encoding, sax.property_schema):
        with pytest.raises(TypeError):
            parser.setProperty(name, 5)
    with pytest.raises(sax.SAXNotRecognizedException):
        parser.setProperty("urn:unknown", None)


def test_namespace_prefixes_are_attributes_too():
    seen = []

    class Handler(sax.ContentHandler):
        def startElementNS(self, name, qname, attrs):
            seen.append((dict(attrs.items()), list(attrs.getQNames())))

    parser = sax.make_parser()
    parser.setFeature(sax.feature_namespaces, True)
    parser.setFeature(sax.feature_namespace_prefixes, True)
    parser.setContentHandler(Handler())
    parser.parse(io.BytesIO(b'<p:a xmlns:p="urn:p" xmlns="urn:a" p:x="1"/>'))
    xmlns = "http://www.w3.org/2000/xmlns/"
    assert seen == [(
        {(xmlns, "p"): "urn:p", (xmlns, "xmlns"): "urn:a",
         ("urn:p", "x"): "1"},
        ["xmlns:p", "xmlns", "p:x"],
    )]


def test_attributes():
    attrs = sax.AttributesImpl({"a": "1", "b": "2"})
    assert (attrs["a"], attrs.getValue("a"), attrs.getValueByQName("a")) == (
        "1", "1", "1")
    assert attrs.getNameByQName("a") == attrs.getQNameByName("a") == "a"
    assert attrs.getType("a") == "CDATA"
    names = ["a", "b"]
    assert list(attrs.getNames()) == list(attrs.getQNames()) == names
    assert list(attrs.keys()) == names
    assert (list(attrs.values()), dict(attrs.items())) == (
        ["1", "2"], {"a": "1", "b": "2"})
    assert "a" in attrs and "z" not in attrs
    assert (attrs.get("a"), attrs.get("z"), attrs.get("z", "no")) == (
        "1", None, "no")
    copy = attrs.copy()
    assert isinstance(copy, sax.AttributesImpl)
    assert dict(copy.items()) == dict(attrs.items())
    for look in (attrs.__getitem__, attrs.getValue, attrs.getValueByQName,
                 attrs.getNameByQName, attrs.getQNameByName):
        with pytest.raises(KeyError):
            look("z")


def test_attributes_with_namespaces():
    a, b = ("urn:p", "a"), (None, "b")
    attrs = sax.AttributesNSImpl({a: "1", b: "2"}, {a: "p:a", b: "b"})
    assert (attrs[a], attrs.getValue(a), attrs.get(a)) == ("1", "1", "1")
    assert attrs.getValueByQName("p:a") == "1"
    assert attrs.getNameByQName("p:a") == a
    assert attrs.getQNameByName(a) == "p:a"
    assert list(attrs.getNames()) == list(attrs.keys()) == [a, b]
    assert list(attrs.getQNames()) == ["p:a", "b"]
    assert a in attrs and "p:a" not in attrs
    copy = attrs.copy()
    assert isinstance(copy, sax.AttributesNSImpl)
    assert copy.getQNameByName(a) == "p:a"
    for look in (attrs.__getitem__, attrs.getValue, attrs.getQNameByName):
        with pytest.raises(KeyError):
            look(("urn:p", "b"))
    for look in (attrs.getValueByQName, attrs.getNameByQName):
        with pytest.raises(KeyError):
            look("a")


def test_escape_with_entities():
    assert sax.escape("a<\xe9", {"\xe9": "&eacute;"}) == "a&lt;&eacute;"
    entities = {"&eacute;": "\xe9"}
    assert sax.unescape("&eacute;&lt;&amp;lt;", entities) == "\xe9<&lt;"
    assert sax.quoteattr("\xe9", {"\xe9": "&eacute;"}) == '"&eacute;"'
    assert sax.quoteattr("a\n\t\r") == '"a&#10;&#9;&#13;"'
    assert sax.quoteattr("\"'") == '"&quot;\'"'


def test_generator_writes_to_stdout(capsys):
    sax.parseString("<a/>", sax.XMLGenerator())
    assert capsys.readouterr().out == (
        '<?xml version="1.0" encoding="iso-8859-1"?>\n<a/>')
