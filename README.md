# pyexi

CPython bindings for [exi](https://github.com/cor-dance/exi), which reads
and writes XML and W3C EXI 1.0. The package is `pyexi`; the module is `exi`.

From this checkout, run `python -m pip install .` in a virtual environment
with CPython 3.11 or later, Python development headers, a C compiler and
Cargo. The extension exposes SAX callbacks for XML and a DOM that reads and
writes XML and EXI.

```python
from exi import dom, sax

document = dom.parseString("<message to='alice'><body>Hello</body></message>")
packet = document.toexi()
assert dom.parseString(packet).documentElement.getAttribute("to") == "alice"

parser = sax.IncrementalParser()
parser.setContentHandler(sax.ContentHandler())
parser.feed(b"<message/>")
parser.close()
```

To test it, install `pytest` and run `python -m pytest tests/python`.
