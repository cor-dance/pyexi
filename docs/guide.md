# Using exi from Python

Each section is one task. The examples run in order, and
`tests/python/test_guide.py` checks them.

```pycon
>>> from exi import dom, sax, xpath, xquery, xslt
```

## Read a document and find things in it

```pycon
>>> orders = dom.parseString('''<orders>
...   <order id="o1" date="2026-12-01"><customer>Ann</customer>
...     <item sku="A1" qty="2" price="9.50"/>
...     <item sku="B2" qty="1" price="20.00"/></order>
...   <order id="o2" date="2026-12-03"><customer>Bo</customer>
...     <item sku="A1" qty="5" price="9.50"/></order>
... </orders>''')
>>> xpath.evaluate('//customer/string()', orders)
['Ann', 'Bo']
```

The result is always a list. Unpack it when you expect one item, so that
any other number is an error:

```pycon
>>> [count] = xpath.evaluate('count(//order)', orders)
>>> count
2
```

A path gives nodes. `string()` gives text, and `xs:decimal()` gives a
`Decimal`:

```pycon
>>> xpath.evaluate('//item/@sku', orders)
[<DOM Attr: sku>, <DOM Attr: sku>, <DOM Attr: sku>]
>>> xpath.evaluate('sum(//item ! (xs:decimal(@price) * xs:integer(@qty)))',
...                orders)
[Decimal('86.5')]
```

Compile an expression that you use often. Pass values as variables, and
never format them into the expression:

```pycon
>>> customer = xpath.XPath('//order[@id = $id]/customer/string()')
>>> customer.evaluate(orders, {'id': 'o2'})
['Bo']
```

Names in a namespace need a prefix, or `''` for names without one:

```pycon
>>> stanza = dom.parseString(
...     "<message xmlns='jabber:client' to='bo'><body>Hi</body></message>")
>>> xpath.evaluate('/message/body/string()', stanza,
...                namespaces={'': 'jabber:client'})
['Hi']
```

## Send small messages

EXI is a compact form of XML. With a schema, names and structure cost
almost nothing:

```pycon
>>> schema = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
...   <xs:element name="reading"><xs:complexType>
...     <xs:sequence>
...       <xs:element name="time" type="xs:dateTime"/>
...       <xs:element name="temp" type="xs:decimal"/>
...     </xs:sequence>
...     <xs:attribute name="sensor" type="xs:string" use="required"/>
...   </xs:complexType></xs:element></xs:schema>'''
>>> text = ('<reading sensor="s1"><time>2026-12-23T08:00:00Z</time>'
...         '<temp>21.5</temp></reading>')
>>> reading = dom.parseString(text, schema=schema)
>>> packet = reading.toexi(schema=schema)
>>> len(text), len(reading.toexi()), len(packet)
(81, 59, 14)
```

The reader needs the same schema. A stream does not say which one it was
written with, so agree on it first:

```pycon
>>> dom.parseString(packet, schema=schema).toxml() == text
True
```

`strict=True` refuses what the schema does not allow. Without it, such a
document is still written, with more bytes:

```pycon
>>> dom.parseString('<reading><rain/></reading>', schema=schema, strict=True)
Traceback (most recent call last):
    ...
exi.dom.ValidationErr: Unencodable: no production for this element here
```

On a connection, send the length before each message. One `parseString`
or parser reads one message, and more input than that is an error:

```pycon
>>> import io, struct
>>> def send(stream, document):
...     packet = document.toexi(schema=schema)
...     stream.write(struct.pack('>I', len(packet)) + packet)
>>> def receive(stream):
...     while size := stream.read(4):
...         packet = stream.read(*struct.unpack('>I', size))
...         yield dom.parseString(packet, schema=schema)
>>> wire = io.BytesIO()
>>> send(wire, reading)
>>> send(wire, reading)
>>> _ = wire.seek(0)
>>> [xpath.evaluate('/reading/temp/string()', r) for r in receive(wire)]
[['21.5'], ['21.5']]
```

### Many messages in one stream (draft)

EXI 2 has the framing and the schema in the stream itself. It is still a
draft: `exi.exi2` will change with it, so use it to try EXI 2, and not for
data that you keep. Both sides need the same version of this package.

```pycon
>>> from exi import exi2
>>> wire = io.BytesIO()
>>> writer = exi2.StreamWriter(wire)
>>> number = writer.grammar(schema)
>>> writer.write(reading, grammar=number, strict=True)
>>> writer.write(reading, grammar=number, strict=True)
```

The reader takes input in pieces of any size. `read()` returns `None` when
it needs more:

```pycon
>>> reader = exi2.StreamReader()
>>> reader.feed(wire.getvalue())
>>> [document.toxml() == text for document in iter(reader.read, None)]
[True, True]
```

`writer.grammar(schema, by_digest=True)` sends 32 bytes in place of the
schema, for a reader made with `StreamReader(known=[schema])`. For documents
too large for memory, `writer.generator()` and `exi2.IncrementalParser` do
the same with SAX events.

## Make a report

XQuery groups, joins and sorts. Maps come back as dicts:

```pycon
>>> report = xquery.XQuery('''
...     for $item in //item
...     group by $sku := string($item/@sku)
...     order by $sku
...     return map { "sku": $sku, "sold": sum($item/xs:integer(@qty)) }''')
>>> report.evaluate(orders)
[{'sku': 'A1', 'sold': 7}, {'sku': 'B2', 'sold': 1}]
```

So JSON is one more line:

```pycon
>>> import json
>>> json.dumps(report.evaluate(orders))
'[{"sku": "A1", "sold": 7}, {"sku": "B2", "sold": 1}]'
```

## Encode JSON as EXI

`exi.json` encodes and decodes W3C EXI for JSON (EXI4JSON), keeping every
digit of a number:

```pycon
>>> from exi import json as exi_json
>>> payload = exi_json.to_exi('{"total":12345678901234567890.5,"ok":true}')
>>> exi_json.from_exi(payload)
'{"total":12345678901234567890.5,"ok":true}'
```

## Make a page

```pycon
>>> page = xslt.Stylesheet('''
...   <xsl:stylesheet version="3.0" expand-text="yes"
...       xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
...     <xsl:output method="html" indent="no"/>
...     <xsl:param name="title"/>
...     <xsl:template match="/">
...       <h1>{$title}</h1>
...       <xsl:apply-templates select="//order"/>
...     </xsl:template>
...     <xsl:template match="order">
...       <p>{customer}: {count(item)}</p>
...     </xsl:template>
...   </xsl:stylesheet>''')
>>> print(page.transform(orders, {'title': 'Orders'}))
<h1>Orders</h1><p>Ann: 2</p><p>Bo: 1</p>
```

`str()` of the result is what `xsl:output` asks for. Its `document` is a
tree that you can query or change.

## Convert files of any size

SAX keeps no tree in memory. Writing 95 MB of XML as EXI takes about
12 MB, or 140 MB with `coding='compression'`, which holds one block. Any reader can feed any writer, so this
turns XML into EXI, and the same with `XMLGenerator` turns it back:

```pycon
>>> source = io.BytesIO(b'<log>' + b'<line>ok</line>' * 10000 + b'</log>')
>>> packed = io.BytesIO()
>>> sax.parse(source, sax.EXIGenerator(packed, coding='compression'))
>>> len(source.getvalue()), len(packed.getvalue()) < 1000
(150011, True)
```

A handler of your own sees each event:

```pycon
>>> class Lines(sax.ContentHandler):
...     count = 0
...     def startElement(self, name, attrs):
...         self.count += name == 'line'
>>> lines = Lines()
>>> sax.parseString(packed.getvalue(), lines)
>>> lines.count
10000
```

## Handle errors

Each module has its own exception. The query modules add the W3C code:

```pycon
>>> try:
...     xpath.evaluate('1 div 0')
... except xpath.XPathError as error:
...     error.code
'FOAR0001'
>>> dom.parseString('<a><b></a>')
Traceback (most recent call last):
    ...
exi.dom.SyntaxErr: Xml: an end tag that does not match the start tag (line 1, column 7)
```

## Take input from strangers

Nothing here reads a file or opens a URL unless you name it. `doc()` and
`xsl:import` see only what you pass:

```pycon
>>> rates = {'urn:rates': '<rates><eur>1.10</eur></rates>'}
>>> xpath.evaluate('doc("urn:rates")//eur/string()', documents=rates)
['1.10']
>>> xpath.evaluate('doc("file:///etc/passwd")')
Traceback (most recent call last):
    ...
exi.xpath.XPathError: err:FODC0002: err:FOUT1170: file:///etc/passwd is not in documents
```

`max_items` limits how much a query may return. Nothing limits its time,
so run a stranger's query in a process that you can stop.
