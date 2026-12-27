use core::ffi::CStr;

use crate::ffi::{ExiPyMethodDef, ExiPyModuleDef, ExiPyTypePtr};
use crate::value::{ExiPyVal, PyResult};

#[allow(non_snake_case)]
pub mod XPath;
#[allow(non_snake_case)]
pub mod XPathError;

static XPATH_DOC: &CStr = cr#"XPath 4.0 on exi.dom documents, from XML or EXI.

>>> import exi.dom, exi.xpath
>>> doc = exi.dom.parseString('<shop><book id="1">Emma</book></shop>')
>>> [book] = exi.xpath.evaluate('//book[@id = 1]', doc)
>>> book.setAttribute('sold', 'yes')
>>> doc.toxml()
'<shop><book id="1" sold="yes">Emma</book></shop>'

A result is always a list. Its nodes are the nodes of the document. Other
values become the nearest Python type: bool, int, float, Decimal, bytes, str,
a dict for a map, a list for an array, and (uri, localname) for a QName.
Dates, times and durations are str, as XML writes them.

XPath sees neighboring Text nodes as one, and gives the first of them.
Call normalize() first on a tree that may have some.
"#;

static EVALUATE_DOC: &CStr = cr#"evaluate(expression, context=None, namespaces=None, variables=None, documents=None)

Compile and evaluate an XPath expression, and return a list.

>>> import exi.xpath
>>> exi.xpath.evaluate('1 to 3')
[1, 2, 3]
>>> exi.xpath.evaluate('$n * 2', variables={'n': 21})
[42]
>>> import exi.dom
>>> doc = exi.dom.parseString('<a xmlns="urn:a"><b/></a>')
>>> exi.xpath.evaluate('p:a/p:b', doc, namespaces={'p': 'urn:a'})
[<DOM Element: b>]
>>> exi.xpath.evaluate('doc("urn:x")/r/string()',
...                    documents={'urn:x': '<r>hi</r>'})
['hi']

Use an XPath object to evaluate one expression many times.
"#;

fn evaluate(
    (): (),
    [expression, context, namespaces, variables, documents]: &[ExiPyVal; 5],
) -> PyResult {
    let xpath = XPath::State::new(&[
        *expression,
        *namespaces,
        ExiPyVal::UNSET,
        ExiPyVal::UNSET,
    ])?;
    xpath.evaluate(&[*context, *variables, *documents, ExiPyVal::UNSET])
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "evaluate"["expression", "context", "namespaces", "variables", "documents"]
        => evaluate, EVALUATE_DOC;
};

static TYPES: &[ExiPyTypePtr] = &[
    ExiPyTypePtr(&XPathError::TYPE_DEF),
    ExiPyTypePtr(&XPath::TYPE_DEF),
    ExiPyTypePtr::NULL,
];

/// Descriptor for the `exi.xpath` submodule.
pub static MODULE: ExiPyModuleDef = ExiPyModuleDef {
    methods: METHODS.as_ptr(),
    types: TYPES.as_ptr(),
    ..ExiPyModuleDef::new(c"xpath", c"exi.xpath", XPATH_DOC)
};
