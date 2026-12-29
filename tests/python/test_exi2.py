"""EXI 2 streams, whose format is a draft, through exi.exi2 and exi.sax."""

import gc
import io

import pytest
from exi import dom, exi2, sax

READING = """<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"
    targetNamespace="urn:s" elementFormDefault="qualified">
  <xs:element name="reading"><xs:complexType>
    <xs:sequence>
      <xs:element name="temp" type="xs:int" maxOccurs="unbounded"/>
    </xs:sequence>
    <xs:attribute name="unit" use="required"><xs:simpleType>
      <xs:restriction base="xs:string">
        <xs:enumeration value="C"/><xs:enumeration value="F"/>
      </xs:restriction></xs:simpleType></xs:attribute>
    <xs:attribute name="at" type="xs:dateTime"/>
  </xs:complexType></xs:element></xs:schema>"""
RECEIPTS = """<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"
    targetNamespace="urn:xmpp:receipts">
  <xs:element name="request"><xs:complexType/></xs:element>
  </xs:schema>"""
TEXT = '<reading xmlns="urn:s" unit="C"><temp>21</temp></reading>'

CODINGS = ["bit-packed", "byte-aligned", "pre-compression", "compression"]


def written(*documents, schemas=(), by_digest=False, **options):
    out = io.BytesIO()
    writer = exi2.StreamWriter(out)
    for schema in schemas:
        writer.grammar(schema, by_digest=by_digest)
    for text in documents:
        writer.write(dom.parseString(text), **options)
    return out.getvalue()


def texts(stream, size=None, **options):
    reader = dom.DocumentStream(version="exi2", **options)
    found = []
    for i in range(0, len(stream), size or len(stream)):
        reader.feed(stream[i:i + (size or len(stream))])
        found += iter(reader.read, None)
    reader.close()
    found += iter(reader.read, None)
    return [document.toxml() for document in found]


# From fixtures/exi2-stream/kilo.tsv of the exi crate: what another
# implementation of the draft wrote.
KILO = {
    "plain": ("<a/>", [], {}, "911203409840"),
    "streamed": ("<a>x</a>", [], {"streamed": True}, "91104098703780"),
    "digest": (
        TEXT, [READING],
        {"grammar": 1, "strict": True, "coding": "byte-aligned",
         "streamed": True},
        "9101837113204291436cd0567dd2b491c3afe3c52eb8df189bb9e1ad4ccdee0fb9bd"
        "110058804000010000001501"),
}


@pytest.mark.parametrize("name", KILO)
def test_same_bytes_as_another_implementation(name):
    text, schemas, options, stream = KILO[name]
    stream = bytes.fromhex(stream)
    assert written(text, schemas=schemas, by_digest=True, **options) == stream
    assert texts(stream, known=schemas) == [text]


def test_xml11():
    stream = bytes.fromhex("9113070dc04098703080")
    reader = dom.DocumentStream(version="exi2")
    reader.feed(stream)
    document = reader.read()
    assert document.xmlVersion == "1.1"
    assert document.documentElement.firstChild.data == "\b"
    out = io.BytesIO()
    exi2.StreamWriter(out).write(document)
    assert out.getvalue() == stream
    out = io.BytesIO()
    exi2.StreamWriter(out).write(document, xml11=True)
    assert out.getvalue() == stream


@pytest.mark.parametrize("coding", CODINGS)
@pytest.mark.parametrize("size", [1, 7, None])
def test_round_trip_in_pieces(coding, size):
    documents = [TEXT, "<a>" + "<b>text</b>" * 3000 + "</a>", TEXT]
    stream = written(*documents, schemas=[READING], grammar=1, coding=coding)
    assert texts(stream, size) == documents


def test_preserve():
    text = '<p:a xmlns:p="urn:p"><!--c--><?t d?></p:a>'
    keep = ["comments", "pis", "prefixes"]
    assert texts(written(text, preserve=keep)) == [text]
    assert texts(written(text)) == ['<a xmlns="urn:p"/>']


def test_grammar_numbers():
    out = io.BytesIO()
    writer = exi2.StreamWriter(out)
    assert [writer.grammar(READING), writer.grammar(RECEIPTS)] == [1, 2]
    writer.write(dom.parseString(TEXT), grammar=1)
    writer.write(dom.parseString("<a/>"))
    writer.padding()
    reader = dom.DocumentStream(version="exi2")
    reader.feed(out.getvalue())
    assert reader.read().toxml() == TEXT
    assert reader.read().toxml() == "<a/>"
    for number in 3, -1, 2 ** 40:
        with pytest.raises((exi2.Exi2Error, ValueError)):
            writer.write(dom.parseString("<a/>"), grammar=number)


def test_known_schemas_as_xsd_or_exig():
    stream = written(TEXT, schemas=[READING], by_digest=True, grammar=1)
    file = exi2.compile_schema(READING)
    assert len(stream) < len(file)
    for known in [READING], (RECEIPTS, READING.encode()), [file]:
        assert texts(stream, known=known) == [TEXT]
    with pytest.raises(dom.DOMException, match="not known"):
        texts(stream, known=[RECEIPTS])


def test_skip_missing():
    out = io.BytesIO()
    writer = exi2.StreamWriter(out)
    writer.grammar(READING, by_digest=True)
    writer.write(dom.parseString(TEXT), grammar=1)
    writer.write(dom.parseString("<a/>"))
    assert texts(out.getvalue(), skip_missing=True) == ["<a/>"]
    writer.write(dom.parseString(TEXT), grammar=1, streamed=True)
    with pytest.raises(dom.DOMException):
        texts(out.getvalue(), skip_missing=True)


def test_embed():
    text = '<message><request xmlns="urn:xmpp:receipts"/></message>'
    embed = {("urn:xmpp:receipts", "request"): 1}
    small = written(text, schemas=[RECEIPTS], by_digest=True, embed=embed)
    plain = written(text, schemas=[RECEIPTS], by_digest=True)
    assert len(small) < len(plain)
    assert texts(small, known=[RECEIPTS]) == [text]
    with pytest.raises(exi2.Exi2Error, match="Unsupported"):
        written(text, schemas=[RECEIPTS], embed=embed, coding="compression")


def test_documents_before_an_error_are_read():
    stream = written("<a/>", "<b/>")
    reader = dom.DocumentStream(version="exi2")
    reader.feed(stream + b"\x7f")
    assert reader.read().toxml() == "<a/>"
    assert reader.read().toxml() == "<b/>"
    for _ in range(2):
        with pytest.raises(dom.DOMException):
            reader.read()


def test_every_cut_is_noticed():
    stream = written(TEXT, schemas=[READING], grammar=1)
    for end in range(len(stream)):
        reader = dom.DocumentStream(version="exi2")
        reader.feed(stream[:end])
        reader.close()
        # Between items a stream may end.
        items = 1 + 2 + len(exi2.compile_schema(READING))
        if end in (1, items):
            assert reader.read() is None
        else:
            with pytest.raises(dom.DOMException):
                reader.read()


def test_documents_outlive_the_reader():
    reader = dom.DocumentStream(version="exi2")
    reader.feed(written("<a><b>1</b></a>", "<c>2</c>") + b"\x12\x03\x40")
    first = reader.read()
    assert reader.read().documentElement.firstChild.data == "2"
    assert reader.read() is None  # inside a third document
    del reader
    gc.collect()
    first.documentElement.appendChild(first.createElement("d"))
    assert first.toxml() == "<a><b>1</b><d/></a>"


def test_writer_arguments():
    for out in None, 1, io.StringIO():
        with pytest.raises((TypeError, AttributeError)):
            exi2.StreamWriter(out)
    writer = exi2.StreamWriter(io.BytesIO())
    document = dom.parseString("<a/>")
    for wrong in "<a/>", None, document.documentElement:
        with pytest.raises(TypeError):
            writer.write(wrong)
    for embed in [], {"a": 0}, {("", "a"): "0"}, {(1, "a"): 0}:
        with pytest.raises(TypeError):
            writer.write(document, embed=embed)
    with pytest.raises(ValueError):
        writer.write(document, coding="zip")
    with pytest.raises(exi2.Exi2Error, match="strict"):
        writer.write(document, strict=True, preserve=["comments"])
    with pytest.raises(exi2.Exi2Error):
        writer.grammar("<not-a-schema/>")
    with pytest.raises(TypeError):
        writer.grammar(None)


def test_a_refused_document_is_left_out():
    out = io.BytesIO()
    writer = exi2.StreamWriter(out)
    writer.grammar(READING)
    bad = dom.parseString(TEXT.replace("21", "warm"))
    before = out.getvalue()
    with pytest.raises(exi2.Exi2Error):
        writer.write(bad, grammar=1, strict=True)
    assert out.getvalue() == before
    writer.write(dom.parseString(TEXT), grammar=1, strict=True)
    assert texts(out.getvalue()) == [TEXT]
    # Some of a streamed document is out already.
    with pytest.raises(exi2.Exi2Error, match="integer"):
        writer.write(bad, grammar=1, strict=True, streamed=True)
    with pytest.raises(exi2.Exi2Error, match="broke off"):
        writer.write(dom.parseString(TEXT))


def test_what_the_file_raises():
    class Full(io.BytesIO):
        def write(self, data):
            if self.tell():
                raise OSError("disk full")
            return super().write(data)

    writer = exi2.StreamWriter(Full())
    with pytest.raises(OSError, match="disk full"):
        writer.write(dom.parseString("<a/>"))
    with pytest.raises(exi2.Exi2Error, match="broke off"):
        writer.padding()


def test_a_file_that_uses_the_writer():
    errors = []

    class Loop(io.BytesIO):
        writer = None

        def write(self, data):
            if self.writer:
                try:
                    self.writer.padding()
                except exi2.Exi2Error as error:
                    errors.append(str(error))
            return super().write(data)

    out = Loop()
    out.writer = exi2.StreamWriter(out)
    out.writer.write(dom.parseString("<a/>"))
    assert errors and "write() cannot use" in errors[0]
    assert texts(out.getvalue()) == ["<a/>"]


def test_generator():
    out = io.BytesIO()
    writer = exi2.StreamWriter(out)
    number = writer.grammar(READING)
    first = writer.generator(grammar=number, strict=True)
    assert isinstance(first, sax.EXIGenerator)
    with pytest.raises(exi2.Exi2Error, match="open"):
        writer.write(dom.parseString("<a/>"))
    sax.parseString(TEXT, first)
    second = writer.generator()
    # The first may not write into the second's document.
    with pytest.raises(sax.SAXException, match="ended"):
        first.startElement("x", {})
    sax.parseString("<b/>", second)
    third = writer.generator()
    third.startElement("c", {})
    writer.cancel()
    with pytest.raises(sax.SAXException):
        third.endElement("c")
    with pytest.raises(exi2.Exi2Error):
        writer.cancel()
    assert texts(out.getvalue()) == [TEXT, "<b/>"]


def test_a_generator_outlives_its_writer():
    out = io.BytesIO()
    generator = exi2.StreamWriter(out).generator()
    gc.collect()
    sax.parseString("<a/>", generator)
    assert texts(out.getvalue()) == ["<a/>"]


class Names(sax.ContentHandler):
    def __init__(self):
        self.events = []

    def startDocument(self):
        self.events.append("(")

    def endDocument(self):
        self.events.append(")")

    def startElement(self, name, attrs):
        self.events.append(name)


@pytest.mark.parametrize("size", [1, 1000])
def test_incremental_parser(size):
    stream = written(TEXT, "<a><b/></a>", schemas=[READING], grammar=1)
    parser = sax.IncrementalParser(version="exi2")
    # Closing it makes it ready for another stream.
    for _ in range(2):
        names = Names()
        parser.setContentHandler(names)
        for i in range(0, len(stream), size):
            parser.feed(stream[i:i + size])
        parser.close()
        assert names.events == ["(", "reading", "temp", ")", "(", "a", "b", ")"]
    names = Names()
    parser.setContentHandler(names)
    parser.parse(io.BytesIO(stream))
    assert len(names.events) == 8


def test_incremental_parser_known_schemas():
    stream = written(TEXT, schemas=[READING], by_digest=True, grammar=1)
    for options, count in ({"known": [READING]}, 4), ({"skip_missing": 1}, 0):
        parser = sax.IncrementalParser(version="exi2", **options)
        names = Names()
        parser.setContentHandler(names)
        parser.feed(stream)
        parser.close()
        assert len(names.events) == count
    with pytest.raises(sax.SAXParseException):
        sax.IncrementalParser(version="exi2").feed(stream)


@pytest.mark.parametrize("data", [b"", b"<a/>", b"\x80\x40\x98\x40", b"\x91\x12"])
def test_incremental_parser_errors(data):
    parser = sax.IncrementalParser(version="exi2")
    parser.setContentHandler(sax.ContentHandler())
    with pytest.raises(sax.SAXParseException):
        parser.feed(data)
        parser.close()


def test_version_1_refuses_exi_2():
    stream = written("<a/>")
    with pytest.raises(dom.DOMException):
        dom.parseString(stream)
    with pytest.raises(sax.SAXException):
        sax.parseString(stream, sax.ContentHandler())
    with pytest.raises(sax.SAXException):
        sax.parseString(stream, sax.ContentHandler(), version="exi1")


def sax_written(*documents, **options):
    out = io.BytesIO()
    generator = sax.EXIGenerator(out, version="exi2", **options)
    for text in documents:
        sax.parseString(text, generator)
    return out.getvalue()


@pytest.mark.parametrize("coding", CODINGS)
def test_sax_generator_writes_what_the_stream_writer_does(coding):
    assert sax_written() == written()
    options = {"coding": coding, "preserve": ["pis"]}
    documents = "<a><?t d?></a>", "<b/>"
    assert sax_written(*documents, **options) == written(*documents, **options)
    assert (sax_written(TEXT, TEXT, schema=READING, strict=True, coding=coding)
            == written(TEXT, TEXT, schemas=[READING], grammar=1, strict=True,
                       coding=coding))


def test_sax_generator_after_an_error():
    out = io.BytesIO()
    generator = sax.EXIGenerator(out, schema=READING, strict=True, version="exi2")
    sax.parseString(TEXT, generator)
    good = out.getvalue()
    for text in TEXT.replace("21", "warm"), TEXT:
        with pytest.raises(sax.SAXException):
            sax.parseString(text, generator)
    assert out.getvalue() == good
    assert texts(good) == [TEXT]


def test_sax_generator_raises_what_the_file_does():
    class Full(io.BytesIO):
        def write(self, data):
            raise OSError("disk full")

    with pytest.raises(OSError, match="disk full"):
        sax.EXIGenerator(Full(), version="exi2")
    with pytest.raises(sax.SAXException):
        sax.EXIGenerator(io.BytesIO(), schema="<no/>", version="exi2")


def test_sax_schema_is_a_known_schema():
    stream = written(TEXT, schemas=[READING], by_digest=True, grammar=1)
    names = Names()
    sax.parseString(stream, names, schema=READING, version="exi2")
    parser = sax.make_parser(version="exi2")
    parser.setContentHandler(names)
    parser.setProperty(sax.property_schema, READING)
    parser.parse(io.BytesIO(stream))
    assert len(names.events) == 8
