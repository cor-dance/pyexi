use core::ffi::CStr;

use crate::ffi::{ExiPyMethodDef, ExiPyModuleDef, ExiPyTypePtr};
use crate::value::{ExiPyVal, PyResult};

#[allow(non_snake_case)]
pub mod XQuery;
#[allow(non_snake_case)]
pub mod XQueryError;

static XQUERY_DOC: &CStr = cr#"XQuery 4.0 on exi.dom documents, from XML or EXI.

>>> import exi.dom, exi.xquery
>>> doc = exi.dom.parseString('<shop><book>Emma</book><book>Dune</book></shop>')
>>> [ul] = exi.xquery.evaluate('''
...     <ul>{for $b in //book order by $b return <li>{string($b)}</li>}</ul>
... ''', doc)
>>> ul.toxml()
'<ul><li>Dune</li><li>Emma</li></ul>'

Results are as in exi.xpath. Nodes that a query builds belong to a new
Document.
"#;

static EVALUATE_DOC: &CStr = cr#"evaluate(query, context=None, namespaces=None, variables=None, documents=None)

Compile and evaluate a query, and return a list.

>>> import exi.xquery
>>> exi.xquery.evaluate('for $n in 1 to 3 return $n * $n')
[1, 4, 9]
>>> import exi.dom
>>> doc = exi.dom.parseString('<a xmlns="urn:a"><b/></a>')
>>> exi.xquery.evaluate('p:a/p:b', doc, namespaces={'p': 'urn:a'})
[<DOM Element: b>]
>>> exi.xquery.evaluate(
...     'declare variable $n external; doc("urn:x")/r/string(), $n',
...     variables={'n': 21}, documents={'urn:x': '<r>hi</r>'})
['hi', 21]

Use an XQuery object to evaluate one query many times.
"#;

fn evaluate(
    (): (),
    [query, context, namespaces, variables, documents]: &[ExiPyVal; 5],
) -> PyResult {
    let unset = ExiPyVal::UNSET;
    let query = XQuery::State::new(&[
        *query,
        *namespaces,
        unset,
        unset,
        unset,
        unset,
    ])?;
    query.evaluate(&[*context, *variables, *documents, unset])
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "evaluate"["query", "context", "namespaces", "variables", "documents"] =>
        evaluate, EVALUATE_DOC;
};

static TYPES: &[ExiPyTypePtr] = &[
    ExiPyTypePtr(&XQueryError::TYPE_DEF),
    ExiPyTypePtr(&XQuery::TYPE_DEF),
    ExiPyTypePtr::NULL,
];

/// Descriptor for the `exi.xquery` submodule.
pub static MODULE: ExiPyModuleDef = ExiPyModuleDef {
    methods: METHODS.as_ptr(),
    types: TYPES.as_ptr(),
    ..ExiPyModuleDef::new(c"xquery", c"exi.xquery", XQUERY_DOC)
};
