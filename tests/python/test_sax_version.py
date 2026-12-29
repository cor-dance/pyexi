"""The version arguments of exi.sax: which format to read or write."""

import io
import itertools

import pytest
from exi import sax


class Events(sax.ContentHandler):
    def __init__(self):
        self.events = []

    def startElement(self, name, attrs):
        self.events.append((name, dict(attrs.items())))

    def characters(self, content):
        self.events.append(content)


def exi(version):
    out = io.BytesIO()
    sax.parseString("<a>x</a>", sax.EXIGenerator(out, version=version))
    return out.getvalue()


INPUTS = {
    "xml1.0": b'<?xml version="1.0"?><a>x</a>',
    "xml1.1": b'<?xml version="1.1"?><a>x</a>',
    "exi1": exi("exi1"),
    "exi2": exi("exi2"),
}


def by_parse(parser, data, handler):
    parser.setContentHandler(handler)
    parser.parse(io.BytesIO(data))


def by_feed(parser, data, handler):
    parser.setContentHandler(handler)
    for byte in data:
        parser.feed(bytes([byte]))
    parser.close()


READERS = {
    "XMLReader": lambda d, h, **o: by_parse(sax.XMLReader(**o), d, h),
    "IncrementalParser":
        lambda d, h, **o: by_feed(sax.IncrementalParser(**o), d, h),
    "make_parser": lambda d, h, **o: by_parse(sax.make_parser(**o), d, h),
    "parse": lambda d, h, **o: sax.parse(io.BytesIO(d), h, **o),
    "parseString": sax.parseString,
}


@pytest.mark.parametrize("read", READERS.values(), ids=READERS)
def test_readers_take_only_the_version_they_are_told(read):
    for version, given in itertools.product([None, *INPUTS], INPUTS):
        handler = Events()
        # EXI 2 is a draft, so it is not detected.
        if version == given or (version is None and given != "exi2"):
            read(INPUTS[given], handler, version=version)
            assert handler.events == [("a", {}), "x"]
        else:
            with pytest.raises(sax.SAXParseException):
                read(INPUTS[given], handler, version=version)
            assert not handler.events


def test_defaults():
    for given in "xml1.0", "xml1.1", "exi1":
        for read in READERS.values():
            read(INPUTS[given], Events())
    out = io.BytesIO()
    sax.parseString("<a>x</a>", sax.EXIGenerator(out))
    assert out.getvalue() == INPUTS["exi1"]
    for options in {}, {"version": None}, {"version": "xml1.0"}:
        out = io.StringIO()
        sax.XMLGenerator(out, **options).startDocument()
        assert 'version="1.0"' in out.getvalue()


def test_no_declaration_is_xml_1_0():
    sax.parseString("<a/>", Events(), version="xml1.0")
    with pytest.raises(sax.SAXParseException, match="not XML 1.1"):
        sax.parseString("<a/>", Events(), version="xml1.1")


def test_a_wrong_version_goes_to_the_error_handler():
    class Errors(sax.ErrorHandler):
        found = []

        def fatalError(self, exception):
            self.found.append(exception)

    for given, version in ("xml1.0", "exi1"), ("exi1", "xml1.0"):
        sax.parseString(INPUTS[given], Events(), Errors(), version=version)
    assert len(Errors.found) == 2


def test_refused_arguments():
    out = io.BytesIO
    readers = [sax.XMLReader, sax.IncrementalParser, sax.make_parser]
    makers = [
        *readers,
        lambda **o: sax.EXIGenerator(out(), **o),
        lambda **o: sax.XMLGenerator(out(), **o),
        lambda **o: sax.parseString("<a/>", Events(), **o),
        lambda **o: sax.parse(out(b"<a/>"), Events(), **o),
    ]
    for make in makers:
        for wrong in "", "xml", "exi3", "EXI1", "1.0":
            with pytest.raises(ValueError, match="version must be"):
                make(version=wrong)
        for wrong in 1, 2, True:
            with pytest.raises(TypeError, match="version must be"):
                make(version=wrong)
    for version in "xml1.0", "xml1.1":
        with pytest.raises(ValueError, match="XMLGenerator"):
            sax.EXIGenerator(out(), version=version)
    for version in "exi1", "exi2":
        with pytest.raises(ValueError, match="EXIGenerator"):
            sax.XMLGenerator(out(), version=version)
    for make in readers:
        for options in {"known": []}, {"skip_missing": True}:
            with pytest.raises(TypeError, match="exi2"):
                make(**options)
        with pytest.raises(sax.SAXException):
            make(version="exi2", known=[b"not a grammar"])


@pytest.mark.parametrize("encoding", ["utf-8", "iso-8859-1", "utf-16"])
def test_xml_1_1_round_trip(encoding):
    text = ('<?xml version="1.1"?><a b="&#2;">&#1;\u20ac&#x85;&#x2028;&#x86;'
            "<c/></a>")
    out = io.BytesIO()
    sax.parseString(
        text, sax.XMLGenerator(out, encoding, version="xml1.1"))
    written = out.getvalue()
    declaration = f'<?xml version="1.1" encoding="{encoding}"?>\n<a'
    assert written.decode(encoding).startswith(declaration)
    first, second = Events(), Events()
    sax.parseString(text, first)
    sax.parseString(written, second, version="xml1.1")
    assert "".join(e for e in second.events if isinstance(e, str)) == (
        "\x01\u20ac\x85\u2028\x86")
    assert first.events[0] == second.events[0] == ("a", {"b": "\x02"})


def test_xml_1_1_to_a_text_file():
    out = io.StringIO()
    generator = sax.XMLGenerator(out, "utf-8", version="xml1.1")
    generator.startElement("a", {})
    generator.characters("\x01")
    generator.endElement("a")
    generator.endDocument()
    # As for XML 1.0, only startDocument() writes a declaration.
    assert out.getvalue() == "<a>&#1;</a>"


def test_xml_1_0_refuses_control_characters():
    generator = sax.XMLGenerator(io.StringIO())
    generator.startElement("a", {})
    with pytest.raises(sax.SAXException):
        generator.characters("\x01")
