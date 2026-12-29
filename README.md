# pyexi

CPython bindings for [exi](https://github.com/cor-dance/exi), which reads
and writes XML and W3C EXI 1.0, and for `exege`, which adds XPath, XQuery
and XSLT 4.0. The package is `pyexi`; the module is `exi`.

| Module | What it does |
|---|---|
| `exi.sax` | Events from XML or EXI. `XMLGenerator` and `EXIGenerator` write them |
| `exi.dom` | A document tree, read from and written to XML or EXI |
| `exi.json` | W3C EXI for JSON (EXI4JSON) encoding and decoding |
| `exi.exi2` | Full control of EXI 2 streams. The format is a draft and will change |
| `exi.xpath` | XPath expressions on `exi.dom` nodes |
| `exi.xquery` | XQuery on the same nodes |
| `exi.xslt` | Stylesheets that make new documents or text |

```python
from exi import dom, json, sax, xpath, xquery, xslt

document = dom.parseString("<message to='alice'><body>Hello</body></message>")
packet = document.toexi()  # smaller than the XML
document = dom.parseString(packet)  # XML and EXI are told apart

encoded = json.to_exi('{"hello":"world"}')
assert json.from_exi(encoded) == '{"hello":"world"}'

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

[docs/guide.md](docs/guide.md) shows how to do common tasks.

Queries and stylesheets read no files and open no URLs. Pass what `doc()`
or `xsl:import` may load as `documents` or `modules`.

From this checkout, run `python -m pip install .` in a virtual environment
with CPython 3.11 or later, Python development headers, a C compiler and
Cargo.

To test it, install `pytest` and run `python -m pytest tests/python`.

`tests/qt4` runs the QT4CG suites for XPath, XQuery and XSLT 4.0 through
Python, about 82,000 cases in three to four minutes:

```sh
git clone --depth 1 https://github.com/qt4cg/qt4tests target/qt4tests
git clone --depth 1 https://github.com/qt4cg/xslt40-test target/xslt40-test
python -m pip install pytest-xdist
python -m pytest -n 6 tests/qt4
python -m pytest tests/qt4 -k "xpath and fn-abs"
```

`tests/qt4/known` lists the cases that are expected to fail, most of them
because `exege` does not have the feature yet. Any other failure is an
error, and so is a listed case that now passes. After an update of `exege`
or the suites, rewrite the lists with `python tests/qt4/run.py --update`.
