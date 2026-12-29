"""exi.dom.DocumentStream, with every version."""

import gc
import io
import os
import socket

import pytest
from exi import dom, exi2

XSD = """<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="n" type="xs:int"/></xs:schema>"""
OTHER = XSD.replace('"n"', '"m"')
VERSIONS = ["xml1.0", "xml1.1", "exi1", "exi2"]
EXI = ["exi1", "exi2"]


def written(*texts, version, options=(), **stream_options):
    file = io.BytesIO()
    stream = dom.DocumentStream(file, version, **stream_options)
    for text in texts:
        stream.write(dom.parseString(text), **dict(options))
    return file.getvalue()


def texts(data, version=None, **options):
    stream = dom.DocumentStream(io.BytesIO(data), version, **options)
    return [document.toxml() for document in stream]


@pytest.mark.parametrize("version", VERSIONS)
def test_round_trip(version):
    data = written("<a>x</a>", version=version)
    declared = '<?xml version="1.1" ?>' if version == "xml1.1" else ""
    assert texts(data, version) == [declared + "<a>x</a>"]
    if version != "exi2":
        assert texts(data) == [declared + "<a>x</a>"]
    for other in {*VERSIONS, None} - {version}:
        if other or version == "exi2":
            with pytest.raises(dom.DOMException):
                texts(data, other)


@pytest.mark.parametrize("version", VERSIONS)
def test_fed_in_pieces(version):
    for size in 1, 5:
        data = written("<a><b>1</b></a>", version=version)
        stream = dom.DocumentStream(version=version)
        found = []
        for i in range(0, len(data), size):
            stream.feed(data[i:i + size])
            found += stream
        stream.close()
        found += stream
        assert [d.documentElement.tagName for d in found] == ["a"]
        assert stream.read() is None


def test_same_bytes_as_toexi():
    document = dom.parseString("<n>7</n>")
    for options in {}, {"schema": XSD, "strict": True}, {
            "coding": "compression", "preserve": ["comments"]}:
        file = io.BytesIO()
        dom.DocumentStream(file, "exi1").write(document, **options)
        assert file.getvalue() == document.toexi(**options)
    # EXI 1.0 is also what is written without a version.
    file = io.BytesIO()
    dom.DocumentStream(file).write(document)
    assert file.getvalue() == document.toexi()


@pytest.mark.parametrize("version", ["xml1.0", "xml1.1", "exi1", None])
def test_only_exi_2_takes_a_second_document(version):
    file = io.BytesIO()
    stream = dom.DocumentStream(file, version)
    stream.write(dom.parseString("<a/>"))
    once = file.getvalue()
    with pytest.raises(dom.InvalidStateErr, match="only an EXI 2"):
        stream.write(dom.parseString("<b/>"))
    assert file.getvalue() == once
    stream = dom.DocumentStream(io.BytesIO(once + once), version)
    with pytest.raises(dom.DOMException):
        list(stream)


@pytest.mark.parametrize("version", EXI)
def test_a_refused_document_is_left_out(version):
    file = io.BytesIO()
    stream = dom.DocumentStream(file, version, schema=XSD)
    with pytest.raises(dom.ValidationErr):
        stream.write(dom.parseString("<n>x</n>"), strict=True)
    assert file.getvalue() == b""
    stream.write(dom.parseString("<n>7</n>"), strict=True)
    assert texts(file.getvalue(), version, schema=XSD) == ["<n>7</n>"]


def test_a_schema_is_sent_once():
    small, large = (
        written(*["<n>7</n>"] * n, version="exi2", options={"schema": XSD})
        for n in (1, 2))
    assert len(large) - len(small) < 12
    assert len(small) > len(exi2.compile_schema(XSD))
    # The same as from a StreamWriter.
    file = io.BytesIO()
    writer = exi2.StreamWriter(file)
    for schema, text in (XSD, "<n>7</n>"), (OTHER, "<m>8</m>"):
        writer.write(dom.parseString(text), grammar=writer.grammar(schema))
    expected, file = file.getvalue(), io.BytesIO()
    stream = dom.DocumentStream(file, "exi2")
    stream.write(dom.parseString("<n>7</n>"), schema=XSD)
    stream.write(dom.parseString("<m>8</m>"), schema=OTHER)
    assert file.getvalue() == expected
    assert texts(expected, "exi2") == ["<n>7</n>", "<m>8</m>"]


def test_a_known_schema_is_named():
    options = {"schema": XSD}
    data = written("<n>7</n>", version="exi2", options=options, known=[XSD])
    assert len(data) < 60
    file = exi2.compile_schema(XSD)
    for known in [XSD], (OTHER, XSD.encode()), [file]:
        assert texts(data, "exi2", known=known) == ["<n>7</n>"]
        again = written(
            "<n>7</n>", version="exi2", options=options, known=known)
        assert again == data
    assert texts(data, "exi2", schema=XSD) == ["<n>7</n>"]
    assert texts(data, "exi2", skip_missing=True) == []
    with pytest.raises(dom.DOMException, match="not known"):
        texts(data, "exi2")


def test_xml_1_1():
    text = '<?xml version="1.1"?><a b="&#1;">&#2;&#x85;&#x2028;</a>'
    document = dom.parseString(text)
    assert document.xmlVersion == "1.1"
    for version in "xml1.1", "exi2":
        file = io.BytesIO()
        dom.DocumentStream(file, version).write(document)
        file.seek(0)
        copy = dom.DocumentStream(file, version).read()
        assert copy.xmlVersion == "1.1"
        assert copy.documentElement.getAttribute("b") == "\x01"
        assert copy.documentElement.firstChild.data == "\x02\x85\u2028"
        assert copy.toxml() == document.toxml()
    with pytest.raises(dom.SyntaxErr):
        dom.DocumentStream(io.BytesIO(), "xml1.0").write(document)
    file = io.BytesIO()
    dom.DocumentStream(file, "xml1.1").write(dom.parseString("<a/>"))
    assert file.getvalue().startswith(b'<?xml version="1.1" encoding="utf-8"')


@pytest.mark.parametrize("encoding", ["utf-8", "utf-16", "iso-8859-1"])
def test_xml_version_of_a_document(encoding):
    for number in "1.0", "1.1":
        text = f'<?xml version="{number}" encoding="{encoding}"?><a>\xe9</a>'
        document = dom.parseString(text.encode(encoding))
        assert document.xmlVersion == number
        assert dom.parseString(text).xmlVersion == number
        again = dom.parseString(document.toxml(encoding))
        assert again.xmlVersion == number
        assert again.documentElement.firstChild.data == "\xe9"
    assert dom.parseString('<a b="1.1"/>').xmlVersion == "1.0"
    assert dom.Document().xmlVersion == "1.0"
    assert dom.parseString(document.toexi()).xmlVersion == "1.0"


def test_xml_1_1_text():
    document = dom.parseString('<?xml version="1.1"?><a>&#1;<b/></a>')
    assert document.documentElement.toxml() == "<a>&#1;<b/></a>"
    assert document.documentElement.firstChild.toxml() == "&#1;"
    pretty = document.toprettyxml(indent="", newl="")
    assert pretty == '<?xml version="1.1" ?><a>&#1;<b/></a>'
    document.xmlVersion = "1.0"
    with pytest.raises(dom.SyntaxErr):
        document.toxml()
    for wrong, error in ("1.2", dom.NotSupportedErr), (1.1, TypeError):
        with pytest.raises(error):
            document.xmlVersion = wrong
    assert document.xmlVersion == "1.0"


def test_a_socket():
    """Each document is there before the next one is sent."""
    ours, theirs = socket.socketpair()
    with ours, theirs, ours.makefile("rwb", buffering=0) as raw, \
            theirs.makefile("rwb") as buffered:
        left = dom.DocumentStream(raw, "exi2")
        right = dom.DocumentStream(buffered, "exi2")
        for i in range(3):
            left.write(dom.parseString(f"<ask>{i}</ask>"))
            assert right.read().toxml() == f"<ask>{i}</ask>"
            right.write(dom.parseString(f"<reply>{i}</reply>"))
            buffered.flush()
            # raw.read1() is not there, and read() returns what it has.
            assert left.read().toxml() == f"<reply>{i}</reply>"
        ours.shutdown(socket.SHUT_WR)
        assert right.read() is None


def test_a_file_that_does_not_block():
    out, into = os.pipe()
    os.set_blocking(out, False)
    with open(out, "rb", buffering=0) as file, open(into, "wb", 0) as pipe:
        stream = dom.DocumentStream(file, "exi2")
        assert stream.read() is None
        pipe.write(written("<a/>", version="exi2"))
        assert stream.read().toxml() == "<a/>"
        assert stream.read() is None


def test_text_input():
    text = '<?xml version="1.0" encoding="utf-16"?><a>\u20ac</a>'
    stream = dom.DocumentStream(io.StringIO(text))
    assert stream.read().toxml() == "<a>\u20ac</a>"
    stream = dom.DocumentStream()
    for char in text:
        stream.feed(char)
    stream.close()
    assert stream.read().toxml() == "<a>\u20ac</a>"


def test_larger_than_a_buffer():
    big = "<a>" + "<b>some text</b>" * 20000 + "</a>"
    for version in "xml1.0", "exi1":
        assert texts(written(big, version=version)) == [big]
    data = written(big, "<c/>", big, version="exi2")
    assert texts(data, "exi2") == [big, "<c/>", big]


def test_after_an_error():
    good = written("<a/>", version="exi2")
    stream = dom.DocumentStream(io.BytesIO(good + b"\x7f"), "exi2")
    assert stream.read().toxml() == "<a/>"
    with pytest.raises(dom.DOMException):
        stream.read()
    with pytest.raises(dom.InvalidStateErr, match="stopped"):
        stream.read()


@pytest.mark.parametrize("version", VERSIONS)
def test_input_cut_short(version):
    data = written("<a>some text</a>", version=version)
    for end in range(2, len(data)):
        with pytest.raises(dom.DOMException):
            texts(data[:end], version)


def test_a_file_that_fails():
    class Full(io.BytesIO):
        def write(self, data):
            raise OSError("disk full")

        read = read1 = write

    for version in VERSIONS:
        stream = dom.DocumentStream(Full(), version)
        with pytest.raises(OSError, match="disk full"):
            stream.write(dom.parseString("<a/>"))
        with pytest.raises(dom.InvalidStateErr, match="broke off"):
            stream.write(dom.parseString("<a/>"))
        with pytest.raises(OSError, match="disk full"):
            stream.read()


def test_a_file_that_uses_the_stream():
    errors = []

    class Loop(io.BytesIO):
        def again(self, use):
            try:
                use()
            except dom.InvalidStateErr as error:
                errors.append(str(error))

        def read1(self, size=-1):
            self.again(self.stream.read)
            return super().read1(size)

        def write(self, data):
            # The document is not in use any more.
            document.documentElement.setAttribute("x", "1")
            self.again(lambda: self.stream.write(document))
            return super().write(data)

    document = dom.parseString("<a/>")
    file = Loop()
    file.stream = dom.DocumentStream(file, "exi2")
    file.stream.write(document)
    assert document.toxml() == '<a x="1"/>'
    file.seek(0)
    assert file.stream.read().toxml() == "<a/>"
    assert len(errors) >= 2
    assert all("cannot use the stream" in error for error in errors)


def test_documents_outlive_the_stream():
    documents = list(dom.DocumentStream(
        io.BytesIO(written("<a>1</a>", "<b>2</b>", version="exi2")), "exi2"))
    gc.collect()
    first, second = documents
    first.documentElement.appendChild(first.createElement("c"))
    assert first.toxml() == "<a>1<c/></a>"
    assert second.toxml() == "<b>2</b>"


def test_subclass():
    class Texts(dom.DocumentStream):
        def __next__(self):
            return super().__next__().toxml()

    data = written("<a/>", "<b/>", version="exi2")
    assert list(Texts(io.BytesIO(data), "exi2")) == ["<a/>", "<b/>"]


def test_arguments():
    for wrong in 1, "name.xml", b"<a/>":
        with pytest.raises(TypeError):
            dom.DocumentStream(wrong)
    with pytest.raises(ValueError, match="version must be"):
        dom.DocumentStream(version="exi3")
    for options in {"known": []}, {"skip_missing": True}:
        with pytest.raises(TypeError, match="exi2"):
            dom.DocumentStream(version="exi1", **options)
    for known in "ab", 1, [1], [None]:
        with pytest.raises(TypeError):
            dom.DocumentStream(version="exi2", known=known)
    with pytest.raises(dom.DOMException):
        dom.DocumentStream(version="exi2", known=[b"not a grammar"])
    with pytest.raises(TypeError, match="not for XML"):
        dom.DocumentStream(version="xml1.0", schema=XSD)
    with pytest.raises(TypeError):
        dom.DocumentStream(version="exi1", schema=1)


def test_write_arguments():
    document = dom.parseString("<a/>")
    stream = dom.DocumentStream(io.BytesIO(), "xml1.0")
    for wrong in "<a/>", None, document.documentElement:
        with pytest.raises(TypeError):
            stream.write(wrong)
    for options in ({"schema": XSD}, {"strict": True}, {"preserve": ["pis"]},
                    {"coding": "compression"}):
        with pytest.raises(TypeError, match="for EXI"):
            stream.write(document, **options)
    with pytest.raises(TypeError, match="binary"):
        dom.DocumentStream(io.StringIO()).write(document)
    with pytest.raises(dom.InvalidStateErr, match="no file"):
        dom.DocumentStream().write(document)


def test_feed_arguments():
    stream = dom.DocumentStream()
    for wrong in 1, None:
        with pytest.raises(TypeError):
            stream.feed(wrong)
    stream.close()
    with pytest.raises(dom.InvalidStateErr, match="closed"):
        stream.feed(b"<a/>")
    with pytest.raises(dom.InvalidStateErr, match="its file"):
        dom.DocumentStream(io.BytesIO()).feed(b"<a/>")
