use alloc::string::String;
use core::ffi::CStr;

use exege::xpath::{CompiledXPath, StaticContext};

use crate::call::free;
use crate::ffi::{ExiPyMethodDef, ExiPyTypeDef};
use crate::query::input::Evaluation;
use crate::query::output::{Exporter, Out};
use crate::query::{describe, raise, static_context, with_stack};
use crate::value::{ExiPyVal, PyError, PyResult};

use super::XPathError;

static DOC: &CStr =
    cr#"XPath(expression, namespaces=None, base_uri=None, static_typing=False)

A compiled XPath 4.0 expression.

namespaces is a dict of the prefixes that the expression uses. The prefix ''
is for element names without one:

>>> import exi.dom, exi.xpath
>>> doc = exi.dom.parseString('<a xmlns="urn:a"><b>1</b><b>2</b></a>')
>>> total = exi.xpath.XPath('sum(/a/b)', namespaces={'': 'urn:a'})
>>> total.evaluate(doc)
[3.0]
>>> str(total)
'<XPath "sum(/a/b)">'

base_uri is what relative URIs in the expression start from:

>>> x = exi.xpath.XPath('doc("b.xml")/b/string()',
...                     base_uri='http://example.com/a.xml')
>>> x.evaluate(documents={'http://example.com/b.xml': '<b>hi</b>'})
['hi']

static_typing enables the optional W3C static typing checks, which refuse what
could fail, before it runs. There could be more than one b here:

>>> try:
...     exi.xpath.XPath('//b + 1', static_typing=True).evaluate(doc)
... except exi.xpath.XPathError as e:
...     print(e)
err:XPTY0004: arithmetic operand may contain multiple items
"#;

static EVALUATE_DOC: &CStr = cr#"evaluate(context=None, variables=None, documents=None, max_items=1000000)

Evaluate the expression and return a list.

context is what '.' stands for: a node, or any other value. variables is a
dict of names and values. A name in a namespace is '{uri}name'.

>>> import exi.dom, exi.xpath
>>> doc = exi.dom.parseString('<a><b id="x"/><b id="y"/></a>')
>>> by_id = exi.xpath.XPath('b[@id = $id]')
>>> by_id.evaluate(doc.documentElement, {'id': 'y'})
[<DOM Element: b>]

An expression reads no files and no network. documents is a dict of what
doc() may read: a Document, or XML or EXI as str or bytes.

>>> exi.xpath.XPath('doc("urn:x")/r/text()/string()').evaluate(
...     documents={'urn:x': '<r>hi</r>'})
['hi']

A sequence of more than max_items is an XPathError. None is no limit.

>>> try:
...     exi.xpath.XPath('1 to 100').evaluate(max_items=10)
... except exi.xpath.XPathError as e:
...     print(e.code)
LIMIT_EXCEEDED
>>> len(exi.xpath.XPath('1 to 100').evaluate(max_items=None))
100
"#;

pub(super) struct State {
    source: String,
    compiled: CompiledXPath,
    statics: StaticContext,
}

fn error(e: exege::Error) -> PyError {
    raise(&XPathError::TYPE_DEF, e)
}

impl State {
    pub(super) fn new(
        [source, namespaces, base_uri, static_typing]: &[ExiPyVal; 4],
    ) -> PyResult<Self> {
        let source = source.text(c"expression must be str")?;
        let statics = static_context(namespaces, base_uri, static_typing)?;
        let compiled =
            with_stack(|| statics.compile(source)).map_err(error)?;
        Ok(Self { source: source.into(), compiled, statics })
    }

    pub(super) fn evaluate(&self, args: &[ExiPyVal; 4]) -> PyResult {
        let evaluation = Evaluation::new(args)?;
        let out = evaluation.run(&self.statics, |ctx| {
            // exege 0.7.1's CompiledXPath::evaluate bypasses
            // Expr::evaluate's static typing check, so call through
            // expr() when enabled.
            let value = if self.statics.is_static_typing() {
                self.compiled.expr().evaluate(ctx)?
            } else {
                self.compiled.evaluate(ctx)?
            };
            Exporter::new(&evaluation.inputs, ctx.docs()).sequence(&value)
        });
        Out::List(out.map_err(error)?).into_py()
    }
}

fn new(args: &[ExiPyVal; 4]) -> PyResult {
    Ok(ExiPyVal::object(State::new(args)?, &TYPE_DEF))
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "evaluate"["context", "variables", "documents", "max_items"] =>
        State::evaluate, EVALUATE_DOC;
};

/// Type descriptor for `exi.xpath.XPath`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(
        "XPath"["expression", "namespaces", "base_uri", "static_typing"] => new
    ),
    new_kw_names: keywords!(
        "expression",
        "namespaces",
        "base_uri",
        "static_typing"
    ),
    free_fn: Some(free::<State>),
    str_fn: getter!(|x: &State| describe("XPath", &x.source)),
    methods: METHODS.as_ptr(),
    ..ExiPyTypeDef::new(c"XPath", c"exi.xpath.XPath", DOC)
};
