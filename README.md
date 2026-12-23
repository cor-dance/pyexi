# pyexi

CPython bindings for [exi](https://github.com/cor-dance/exi), which reads
and writes XML and W3C EXI 1.0, and for `exege`, which adds XPath, XQuery
and XSLT 4.0. The package is `pyexi`; the module is `exi`.

| Module | What it does |
|---|---|
| `exi.sax` | Events from XML or EXI. `XMLGenerator` and `EXIGenerator` write them |
| `exi.dom` | A document tree, read from and written to XML or EXI |
| `exi.xpath` | XPath expressions on `exi.dom` nodes |
| `exi.xquery` | XQuery on the same nodes |
| `exi.xslt` | Stylesheets that make new documents or text |

```python
from exi import dom, sax, xpath, xquery, xslt

document = dom.parseString("<message to='alice'><body>Hello</body></message>")
packet = document.toexi()  # smaller than the XML
document = dom.parseString(packet)  # XML and EXI are told apart

[body] = xpath.evaluate("/message/body", document)
assert body.firstChild.data == "Hello"

[reply] = xquery.evaluate("<message to='{/message/@to}'/>", document)
assert reply.toxml() == '<message to="alice"/>'

parser = sax.IncrementalParser()
parser.setContentHandler(sax.ContentHandler())
parser.feed(packet)  # or b"<message/>", in pieces of any size
parser.close()
```

`toexi()` and `EXIGenerator` leave out comments, processing instructions,
the doctype and prefixes unless `preserve` names them.

Queries and stylesheets read no files and open no URLs. Pass what `doc()`
or `xsl:import` may load as `documents` or `modules`.

From this checkout, run `python -m pip install .` in a virtual environment
with CPython 3.11 or later, Python development headers, a C compiler and
Cargo.

To test it, install `pytest` and run `python -m pytest tests/python`.
