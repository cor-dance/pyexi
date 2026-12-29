use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Ref, RefCell};
use core::ffi::CStr;

use exege::xdm::{DocSet, Item, Node};
use exege::xslt::{
    CompileOptions, MemoryResolver, MessageListener, ModuleResolver,
    ResolvedModule, ResultDocument, Stylesheet, TransformOptions,
};
use exi::OwnedName;
use exi::dom::Document;

use crate::call::free;
use crate::dom;
use crate::dom::inner::DomNodeHandle;
use crate::ffi::{ExiPyMethodDef, ExiPyTypeDef};
use crate::query::input::{Inputs, max_items};
use crate::query::output::{Exporter, Out};
use crate::query::{
    MAX_CALLS, MAX_EXPR_NESTING, each_name, name, raise, with_stack,
};
use crate::sax::host::{HostRef, dict};
use crate::value::{ExiPyVal, PyError, PyResult};

use super::{Result, XSLTError};

static DOC: &CStr =
    cr#"Stylesheet(source, modules=None, base_uri=None, static_params=None)

A compiled XSLT 4.0 stylesheet. source is a Document, or XML or EXI as str or
bytes.

modules is a dict of the stylesheets that xsl:import and xsl:include name, and
of packages for xsl:use-package. Nothing is read from files or the network.

>>> import exi.dom, exi.xslt
>>> xsl = 'version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"'
>>> lib = f'''<xsl:stylesheet {xsl}>
...     <xsl:template match="b"><i/></xsl:template></xsl:stylesheet>'''
>>> main = f'''<xsl:stylesheet {xsl}>
...     <xsl:import href="lib.xsl"/></xsl:stylesheet>'''
>>> sheet = exi.xslt.Stylesheet(main, modules={'lib.xsl': lib})
>>> str(sheet.transform(exi.dom.parseString('<b/>')))
'<?xml version="1.0" encoding="UTF-8"?><i/>'

base_uri is what relative URIs start from:

>>> sheet = exi.xslt.Stylesheet(main, {'http://example.com/lib.xsl': lib},
...                             base_uri='http://example.com/main.xsl')
>>> str(sheet.transform(exi.dom.parseString('<b/>')))
'<?xml version="1.0" encoding="UTF-8"?><i/>'

A package has its name inside, so its name in modules may be any:

>>> lib = f'''<xsl:package name="urn:lib" package-version="1.0" {xsl}>
...     <xsl:template name="t" visibility="public"><i/></xsl:template>
...     </xsl:package>'''
>>> main = f'''<xsl:package name="urn:main" package-version="1.0" {xsl}>
...     <xsl:use-package name="urn:lib"/>
...     <xsl:template name="xsl:initial-template" visibility="public">
...     <xsl:call-template name="t"/></xsl:template></xsl:package>'''
>>> str(exi.xslt.Stylesheet(main, modules={'lib': lib}).transform())
'<?xml version="1.0" encoding="UTF-8"?><i/>'

static_params is a dict of values for the parameters that have static="yes",
which are read while the stylesheet compiles:

>>> source = f'''<xsl:stylesheet {xsl}>
...     <xsl:param name="debug" static="yes" select="false()"/>
...     <xsl:template name="xsl:initial-template">
...     <i><b xsl:use-when="$debug"/></i></xsl:template></xsl:stylesheet>'''
>>> sheet = exi.xslt.Stylesheet(source, static_params={'debug': True})
>>> str(sheet.transform())
'<?xml version="1.0" encoding="UTF-8"?><i><b/></i>'
"#;

static TRANSFORM_DOC: &CStr = cr#"transform(source=None, params=None, mode=None, template=None, documents=None, max_items=1000000)

Run the stylesheet and return a Result. source is a node, and does not change.

params is a dict of names and values for the stylesheet's parameters. mode and
template name where to start. Without a source, that is the template
xsl:initial-template. A name in a namespace is '{uri}name'.

>>> import exi.dom, exi.xslt
>>> sheet = exi.xslt.Stylesheet('''
...     <xsl:stylesheet version="3.0"
...         xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
...       <xsl:param name="kind"/>
...       <xsl:template match="/"><p class="{$kind}"/></xsl:template>
...     </xsl:stylesheet>''')
>>> doc = exi.dom.parseString('<a/>')
>>> sheet.transform(doc, {'kind': 'new'}).document.documentElement.toxml()
'<p class="new"/>'

documents is a dict of what doc() and document() may read, as for
XPath.evaluate(). A result with more nodes than max_items is an XSLTError.

>>> sheet = exi.xslt.Stylesheet('''
...     <xsl:stylesheet version="3.0"
...         xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
...       <xsl:template match="a" mode="short"><s/></xsl:template>
...       <xsl:template name="other">
...         <o><xsl:value-of select="doc('urn:x')"/></o></xsl:template>
...       <xsl:template name="many">
...         <xsl:for-each select="1 to 100"><i/></xsl:for-each></xsl:template>
...     </xsl:stylesheet>''')
>>> sheet.transform(doc, mode='short').document.toxml()
'<s/>'
>>> result = sheet.transform(template='other',
...                          documents={'urn:x': '<r>hi</r>'})
>>> result.document.toxml()
'<o>hi</o>'
>>> try:
...     sheet.transform(template='many', max_items=10)
... except exi.xslt.XSLTError as e:
...     print(e.code)
LIMIT_EXCEEDED
"#;

const XSL: &str = "http://www.w3.org/1999/XSL/Transform";

pub(super) fn error(e: exege::Error) -> PyError {
    raise(&XSLTError::TYPE_DEF, e)
}

/// A stylesheet given as a `Document`, or as XML or EXI.
fn stylesheet(source: &ExiPyVal) -> PyResult<DomNodeHandle> {
    let msg = c"a stylesheet must be a Document, str or bytes";
    if source.as_bytes().is_some() {
        return Ok(dom::document(source, None, false)?);
    }
    let doc = DomNodeHandle::arg(source, &dom::Document::TYPE_DEF, msg)?;
    Ok(DomNodeHandle { doc: doc.doc.clone(), node: doc.node })
}

/// Finds modules in the `modules` argument.
///
/// | Looked up | For |
/// |---|---|
/// | `href` below the base URI, when that is a relative path | `lib.xsl` from `shared/main.xsl` |
/// | `href` as it is written | anything else, such as an absolute URI |
/// | `href` joined to the base URI | `lib.xsl` from `http://example.com/main.xsl` |
struct Modules<'a> {
    paths: MemoryResolver<'a, 'static>,
    docs: Vec<(&'a str, &'a Document<'static>)>,
}

impl ModuleResolver<'static> for Modules<'_> {
    fn resolve<'a>(
        &'a self,
        href: &str,
        base: Option<&str>,
    ) -> exege::Result<ResolvedModule<'a, 'static>> {
        self.paths.resolve(href, base).or_else(|e| {
            let find = |uri: &str| self.docs.iter().find(|(n, _)| *n == uri);
            find(href)
                .or_else(|| find(&join(base?, href)?))
                .map(|&(uri, document)| ResolvedModule { uri, document })
                .ok_or(e)
        })
    }

    fn packages<'a>(&'a self, name: &str) -> Vec<ResolvedModule<'a, 'static>> {
        let is_named = |doc: &Document<'static>| {
            doc.root().is_some_and(|root| {
                doc.name(root).is_some_and(|n| n.is(XSL, "package"))
                    && doc.attribute(root, "name").as_deref() == Some(name)
            })
        };
        let named = self.docs.iter().filter(|(_, doc)| is_named(doc));
        named
            .map(|&(uri, document)| ResolvedModule { uri, document })
            .collect()
    }
}

/// A relative path joined to an absolute URI (RFC 3986 §5.2), or `None`
/// if either is something else.
fn join(base: &str, href: &str) -> Option<String> {
    let (scheme, rest) = base.split_once("://")?;
    let is_path = |c: char| !matches!(c, ':' | '?' | '#');
    if href.starts_with("//") || !href.chars().all(is_path) {
        return None;
    }
    let rest = rest.split(['?', '#']).next()?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let mut segments: Vec<&str> = path.split('/').collect();
    segments.pop();
    if href.starts_with('/') {
        segments.clear();
    }
    let href = href.strip_prefix('/').unwrap_or(href);
    for segment in href.split('/') {
        match segment {
            "." => {}
            ".." => drop(segments.pop()),
            _ => segments.push(segment),
        }
    }
    Some(format!("{scheme}://{host}/{}", segments.join("/")))
}

fn new(
    [source, modules, base_uri, static_params]: &[ExiPyVal; 4],
) -> PyResult {
    let main = stylesheet(source)?;
    let mut named: Vec<(String, DomNodeHandle)> = Vec::new();
    each_name(modules, c"modules must be a dict of names and stylesheets", {
        |name, source| {
            named.push((name.into(), stylesheet(source)?));
            Ok(())
        }
    })?;
    let trees: Vec<(&str, Ref<'_, _>)> =
        named.iter().map(|(n, doc)| (n.as_str(), doc.tree())).collect();
    let mut resolver =
        Modules { paths: MemoryResolver::new(), docs: Vec::new() };
    for (name, doc) in &trees {
        resolver.paths.add(name, doc);
        resolver.docs.push((name, doc));
    }
    let tree = main.tree();
    let mut options = CompileOptions::new()
        .with_resolver(&resolver)
        .with_max_nesting(MAX_EXPR_NESTING);
    let base_uri = base_uri.opt_text(c"base_uri must be str")?;
    if let Some(uri) = base_uri.or(tree.url()) {
        options = options.with_base_uri(uri);
    }
    let msg = c"static_params must be a dict of names and values";
    for (name, value) in Inputs::new()?.variables(static_params, msg)? {
        options = options.with_static_param(name, value);
    }
    let sheet = with_stack(|| Stylesheet::compile_with(&tree, &options))
        .map_err(error)?;
    Ok(ExiPyVal::object(sheet, &TYPE_DEF))
}

#[derive(Default)]
struct Messages(RefCell<Vec<String>>);

impl MessageListener for Messages {
    fn message(&self, xml: &str, _terminate: bool) {
        self.0.borrow_mut().push(xml.into());
    }
}

/// One result without its Python objects.
struct Delivered {
    uri: Option<Box<str>>,
    value: exege::Result<Vec<Out>>,
    document: Option<DomNodeHandle>,
    text: exege::Result<String>,
}

fn deliver(
    result: ResultDocument,
    docs: &DocSet<'_, 'static>,
    exporter: &mut Exporter<'_, '_>,
) -> Delivered {
    let text = result.serialize(docs);
    let value = exporter.sequence(&result.value);
    let document = match (result.value.len(), result.value.first()) {
        (1, Some(Item::Node(Node::Dom { doc, id }))) => {
            let is_document =
                docs.get(*doc).is_some_and(|view| view.document_node() == *id);
            is_document.then(|| exporter.node(*doc, *id).ok()).flatten()
        }
        _ => None,
    };
    Delivered { uri: result.uri, value, document, text }
}

impl Delivered {
    fn into_state(
        self,
        secondary: HostRef,
        messages: Vec<String>,
    ) -> PyResult<Result::State> {
        let value = match self.value {
            Ok(items) => {
                let list = HostRef::from_val(&Out::List(items).into_py()?);
                Ok(list.ok_or(PyError::runtime(c"no list"))?)
            }
            Err(e) => Err(e),
        };
        Ok(Result::State {
            value,
            document: self.document,
            text: self.text,
            secondary,
            messages,
        })
    }
}

fn opt_name(
    arg: &ExiPyVal,
    msg: &'static CStr,
) -> PyResult<Option<OwnedName>> {
    arg.opt_text(msg)?.map(name).transpose()
}

fn transform(
    sheet: &Stylesheet,
    [source, params, mode, template, documents, limit]: &[ExiPyVal; 6],
) -> PyResult {
    let mut inputs = Inputs::new()?;
    let source = match source.given() {
        None => None,
        Some(source) => {
            let item = inputs.value(source)?;
            match item.first() {
                Some(Item::Node(node)) => Some(node.clone()),
                _ => {
                    let msg = c"source must be a Node or None";
                    return Err(PyError::type_error(msg));
                }
            }
        }
    };
    let messages = Rc::new(Messages::default());
    let limit = max_items(limit)?;
    let mut options = TransformOptions::new()
        .with_message_listener(messages.clone())
        .with_max_depth(MAX_CALLS)
        .with_max_output_nodes(limit)
        .with_max_sequence_len(limit);
    let msg = c"params must be a dict of names and values";
    for (name, value) in inputs.variables(params, msg)? {
        options = options.with_param(name, value);
    }
    inputs.documents(documents)?;
    options = options.with_text_resolver(inputs.texts());
    let mode = opt_name(mode, c"mode must be str")?;
    let template = opt_name(template, c"template must be str")?
        .or((source.is_none() && mode.is_none())
            .then(|| OwnedName::new(XSL, "initial-template")));
    if let Some(mode) = mode {
        options = options.with_mode(mode);
    }
    if let Some(template) = template {
        options = options.with_initial_template(template);
    }
    let results = inputs
        .with_docs(|docs| {
            with_stack(|| {
                let results =
                    sheet.execute(docs, source.as_ref(), &options)?;
                let mut exporter = Exporter::new(&inputs, docs);
                Ok(results
                    .into_iter()
                    .map(|r| deliver(r, docs, &mut exporter))
                    .collect::<Vec<_>>())
            })
        })
        .map_err(error)?;
    let mut results = results.into_iter();
    let Some(main) = results.next() else {
        return Err(PyError::runtime(c"the stylesheet made no result"));
    };
    let mut secondary = Vec::new();
    for other in results {
        let uri: ExiPyVal = other.uri.as_deref().into();
        let state =
            other.into_state(dict::<ExiPyVal, ExiPyVal>([])?, Vec::new())?;
        secondary.push((uri, state.into_object()));
    }
    let messages = messages.0.take();
    Ok(main.into_state(dict(secondary)?, messages)?.into_object())
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "transform"
        ["source", "params", "mode", "template", "documents", "max_items"] =>
        transform, TRANSFORM_DOC;
};

/// Type descriptor for `exi.xslt.Stylesheet`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(
        "Stylesheet"["source", "modules", "base_uri", "static_params"] => new
    ),
    new_kw_names: keywords!("source", "modules", "base_uri", "static_params"),
    free_fn: Some(free::<Stylesheet>),
    methods: METHODS.as_ptr(),
    ..ExiPyTypeDef::new(c"Stylesheet", c"exi.xslt.Stylesheet", DOC)
};
