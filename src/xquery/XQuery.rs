use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::CStr;

use exege::xquery::{ModuleResolver, ModuleSource, Query};

use exege::xpath::StaticContext;

use crate::call::free;
use crate::ffi::{ExiPyMethodDef, ExiPyTypeDef};
use crate::query::input::Evaluation;
use crate::query::output::{Exporter, Out};
use crate::query::{describe, each_name, raise, static_context, with_stack};
use crate::value::{ExiPyVal, PyError, PyResult};

use super::XQueryError;

static DOC: &CStr =
    cr#"XQuery(query, namespaces=None, modules=None, base_uri=None, schemas=None, static_typing=False)

A compiled XQuery 4.0 query. Its prolog declares the variables it takes:

>>> import exi.xquery
>>> twice = exi.xquery.XQuery('declare variable $n external; $n * 2')
>>> twice.evaluate(variables={'n': 21})
[42]
>>> str(exi.xquery.XQuery('1 + 1'))
'<XQuery "1 + 1">'

modules is a dict of the library modules that the query may import, by
namespace:

>>> lib = "module namespace m = 'urn:m'; declare function m:f() { 7 };"
>>> exi.xquery.XQuery("import module namespace m = 'urn:m'; m:f()",
...                   modules={'urn:m': lib}).evaluate()
[7]

namespaces is a dict of the prefixes that the query uses without declaring
them, and base_uri is what its relative URIs start from:

>>> import exi.dom
>>> q = exi.xquery.XQuery('p:a/string(), doc("b.xml")/b/string()',
...                       namespaces={'p': 'urn:a'},
...                       base_uri='http://example.com/a.xq')
>>> q.evaluate(exi.dom.parseString('<a xmlns="urn:a">1</a>'),
...            documents={'http://example.com/b.xml': '<b>2</b>'})
['1', '2']

schemas is a dict of XSD schema documents (str or bytes) keyed by URI or
location for import schema and fn:xsd-validator:

>>> xsd = '''<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"
...     targetNamespace="urn:n"><xs:element name="n" type="xs:integer"/>
...     </xs:schema>'''
>>> exi.xquery.XQuery('''import schema namespace s = "urn:n";
...     data(validate { <s:n>42</s:n> })''', schemas={'urn:n': xsd}).evaluate()
[42]

static_typing enables the optional W3C static typing checks, which refuse what
could fail, before it runs. There could be more than one b here:

>>> try:
...     exi.xquery.XQuery('//b + 1', static_typing=True)
... except exi.xquery.XQueryError as e:
...     print(e)
err:XPTY0004: arithmetic operand may contain multiple items
"#;

static EVALUATE_DOC: &CStr = cr#"evaluate(context=None, variables=None, documents=None, max_items=1000000)

Evaluate the query and return a list. The arguments are those of XPath.evaluate().

>>> import exi.dom, exi.xquery
>>> doc = exi.dom.parseString('<a><b/></a>')
>>> exi.xquery.XQuery('/a/b').evaluate(doc)[0].parentNode.tagName
'a'

>>> q = exi.xquery.XQuery(
...     'declare variable $n external; doc("urn:x")/r/string(), $n')
>>> q.evaluate(variables={'n': 21}, documents={'urn:x': '<r>hi</r>'})
['hi', 21]
>>> try:
...     exi.xquery.XQuery('1 to 100').evaluate(max_items=10)
... except exi.xquery.XQueryError as e:
...     print(e.code)
LIMIT_EXCEEDED
>>> len(exi.xquery.XQuery('1 to 100').evaluate(max_items=None))
100
"#;

static SERIALIZE_DOC: &CStr = cr#"serialize(context=None, variables=None, documents=None, max_items=1000000)

Evaluate the query and return its result as text. The query's output
declarations choose the form.

>>> import exi.xquery
>>> exi.xquery.XQuery('''
...     declare namespace output =
...         "http://www.w3.org/2010/xslt-xquery-serialization";
...     declare option output:method "json";
...     map { "a": 1 }
... ''').serialize()
'{"a":1}'

The arguments are those of evaluate():

>>> import exi.dom
>>> q = exi.xquery.XQuery('''declare variable $n external;
...     <o>{string(/a), $n, string(doc("urn:x"))}</o>''')
>>> q.serialize(exi.dom.parseString('<a>b</a>'), {'n': 21},
...             {'urn:x': '<r>hi</r>'}, max_items=100)
'<?xml version="1.0" encoding="UTF-8"?><o>b 21 hi</o>'
"#;

pub(super) struct State {
    source: String,
    query: Query,
    statics: StaticContext,
}

fn error(e: exege::Error) -> PyError {
    raise(&XQueryError::TYPE_DEF, e)
}

struct Resolver {
    modules: Vec<(String, String)>,
    schemas: Vec<(String, Vec<u8>)>,
}

impl ModuleResolver for Resolver {
    fn modules(
        &self,
        uri: &str,
        hints: &[String],
    ) -> exege::Result<Vec<ModuleSource>> {
        self.modules.modules(uri, hints)
    }

    fn schemas(
        &self,
        uri: &str,
        hints: &[String],
    ) -> exege::Result<Vec<(String, Vec<u8>)>> {
        let mut out: Vec<(String, Vec<u8>)> = Vec::new();
        for (loc, bytes) in &self.schemas {
            let matches = loc == uri || hints.iter().any(|h| h == loc);
            if matches && !out.iter().any(|(u, _)| u == loc) {
                out.push((loc.clone(), bytes.clone()));
            }
        }
        Ok(out)
    }
}

impl State {
    pub(super) fn new(
        [source, namespaces, modules, base_uri, schemas, static_typing]: &[ExiPyVal;
            6],
    ) -> PyResult<Self> {
        let source = source.text(c"query must be str")?;
        let statics = static_context(namespaces, base_uri, static_typing)?;
        let mut library: Vec<(String, String)> = Vec::new();
        let msg = c"modules must be a dict of namespaces and str";
        each_name(modules, msg, |uri, text| {
            library.push((uri.into(), text.text(msg)?.into()));
            Ok(())
        })?;
        let mut xsd: Vec<(String, Vec<u8>)> = Vec::new();
        let smsg = c"schemas must be a dict of URIs and str or bytes";
        each_name(schemas, smsg, |uri, value| {
            let bytes = value.as_bytes().ok_or(PyError::type_error(smsg))?;
            xsd.push((uri.into(), bytes.to_vec()));
            Ok(())
        })?;
        let resolver = Resolver { modules: library, schemas: xsd };
        let query = with_stack(|| {
            Query::compile_with(source, &statics, Some(&resolver))
        })
        .map_err(error)?;
        Ok(Self { source: source.into(), query, statics })
    }

    pub(super) fn evaluate(&self, args: &[ExiPyVal; 4]) -> PyResult {
        let evaluation = Evaluation::new(args)?;
        let out = evaluation.run(&self.statics, |ctx| {
            let value = self.query.evaluate_in(ctx)?;
            Exporter::new(&evaluation.inputs, ctx.docs()).sequence(&value)
        });
        Out::List(out.map_err(error)?).into_py()
    }

    fn serialize(&self, args: &[ExiPyVal; 4]) -> PyResult<String> {
        Evaluation::new(args)?
            .run(&self.statics, |ctx| {
                let value = self.query.evaluate_in(ctx)?;
                self.query.serialize(&value, ctx)
            })
            .map_err(error)
    }
}

fn new(args: &[ExiPyVal; 6]) -> PyResult {
    Ok(ExiPyVal::object(State::new(args)?, &TYPE_DEF))
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "evaluate"["context", "variables", "documents", "max_items"] =>
        State::evaluate, EVALUATE_DOC;
    "serialize"["context", "variables", "documents", "max_items"] =>
        State::serialize, SERIALIZE_DOC;
};

/// Type descriptor for `exi.xquery.XQuery`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(
        "XQuery"
            [
                "query",
                "namespaces",
                "modules",
                "base_uri",
                "schemas",
                "static_typing"
            ] => new
    ),
    new_kw_names: keywords!(
        "query",
        "namespaces",
        "modules",
        "base_uri",
        "schemas",
        "static_typing"
    ),
    free_fn: Some(free::<State>),
    str_fn: getter!(|x: &State| describe("XQuery", &x.source)),
    methods: METHODS.as_ptr(),
    ..ExiPyTypeDef::new(c"XQuery", c"exi.xquery.XQuery", DOC)
};
