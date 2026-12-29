//! Python arguments as XDM values, and the documents a query may read.

use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;
use core::ffi::CStr;

use exege::xdm::{
    Atomic, DecimalValue, DocId, DocSet, Integer, Item, Node, Sequence,
    XdmArray, XdmMap,
};
use exege::xpath::{DynamicContext, StaticContext, TextResolver};
use exege::{Error, ErrorCode};
use exi::OwnedName;

use crate::codec::is_exi;
use crate::dom;
use crate::dom::inner::{DomDocInner, DomNodeHandle};
use crate::sax::host::{
    HostRef, Kind, as_bytes_val, dict_foreach, inspect, map_list,
};
use crate::value::{ExiPyVal, ExiPyValTag, PyError, PyResult};

use super::{MAX_CALLS, with_stack};

/// How deep lists and dicts may nest. One that holds itself has no end.
const MAX_NESTING: usize = 64;

/// How many items a sequence, or nodes a result, may have when the
/// caller gives no `max_items`. This is `exege`'s default.
const MAX_ITEMS: usize = 1_000_000;

/// The documents and values of one evaluation. Nothing else can be
/// read: there is no access to files or the network.
pub struct Inputs {
    /// Each at the index that its [`DocId`] has.
    pub docs: Vec<Rc<RefCell<DomDocInner>>>,
    texts: BTreeMap<String, String>,
    /// Lends its string pool when no other document is there.
    spare: DomNodeHandle,
}

impl Inputs {
    pub fn new() -> PyResult<Self> {
        Ok(Self {
            docs: Vec::new(),
            texts: BTreeMap::new(),
            spare: DomDocInner::new_empty(c"failed to allocate Document")?,
        })
    }

    fn doc_id(&mut self, doc: &Rc<RefCell<DomDocInner>>) -> DocId {
        let known = self.docs.iter().position(|d| Rc::ptr_eq(d, doc));
        let index = known.unwrap_or_else(|| {
            self.docs.push(doc.clone());
            self.docs.len() - 1
        });
        DocId(index as u32)
    }

    fn node(&mut self, node: &DomNodeHandle) -> Node {
        Node::dom(self.doc_id(&node.doc), node.node)
    }

    /// Adds the `documents` argument, a dict of URIs and what is there.
    ///
    /// | Value | Read by |
    /// |---|---|
    /// | `Document`, EXI | `doc()`, `document()` |
    /// | text | the same as XML, and `unparsed-text()`, `json-doc()` |
    pub fn documents(&mut self, arg: &ExiPyVal) -> PyResult<()> {
        let msg = c"documents must be a dict of URIs and Document, str or bytes values";
        super::each_name(arg, msg, |uri, value| {
            if value.has_handle(&dom::Document::TYPE_DEF) {
                let doc =
                    DomNodeHandle::arg(value, &dom::Document::TYPE_DEF, msg)?;
                let known = doc.tree().url().map(String::from);
                match known {
                    None => doc.tree_mut().set_url(uri),
                    Some(known) if known == uri => {}
                    Some(_) => {
                        return Err(PyError::value_error(
                            c"the Document already has another documentURI",
                        ));
                    }
                }
                self.doc_id(&doc.doc);
                return Ok(());
            }
            let bytes = value.as_bytes().ok_or(PyError::type_error(msg))?;
            match core::str::from_utf8(bytes) {
                Ok(text) if !is_exi(bytes) => {
                    self.texts.insert(uri.into(), text.into());
                }
                _ => {
                    let doc = dom::document(value, None, false)?;
                    doc.tree_mut().set_url(uri);
                    self.doc_id(&doc.doc);
                }
            }
            Ok(())
        })
    }

    /// A Python value as a sequence.
    pub fn value(&mut self, value: &ExiPyVal) -> PyResult<Sequence> {
        self.nested(value, 0)
    }

    fn nested(&mut self, v: &ExiPyVal, depth: usize) -> PyResult<Sequence> {
        if depth > MAX_NESTING {
            return Err(PyError::value_error(TOO_DEEP));
        }
        let Some(obj) = (match v.tag {
            ExiPyValTag::PyObj => HostRef::from_val(v),
            _ => None,
        }) else {
            return self.item(v);
        };
        let number = |text: &HostRef,
                      parse: fn(&str) -> exege::Result<Atomic>|
         -> PyResult<Sequence> {
            let text = as_bytes_val(text);
            let atomic = text.as_ref().and_then(ExiPyVal::as_utf8);
            atomic.and_then(|t| parse(t).ok()).map(Sequence::from).ok_or(
                PyError::value_error(c"the number has no XPath equivalent"),
            )
        };
        match inspect(&obj)? {
            Kind::Float(text) => {
                number(&text, |t| Ok(Atomic::double(float(t)?)))
            }
            Kind::Int(text) => {
                number(&text, |t| Integer::parse(t).map(Atomic::Integer))
            }
            Kind::Decimal(text) => {
                number(&text, |t| DecimalValue::parse(t).map(Atomic::Decimal))
            }
            Kind::List => {
                let items =
                    map_list(&obj, |item| self.member(item, depth + 1))?;
                Ok(items.into_iter().flatten().collect())
            }
            Kind::Dict => {
                let mut map = XdmMap::new();
                let mut result = Ok(());
                dict_foreach(&obj, |key, value| {
                    result = self.nested(key, depth + 1).and_then(|key| {
                        let key = match (key.len(), key.first()) {
                            (1, Some(Item::Atomic(key))) => key.clone(),
                            _ => return Err(PyError::type_error(KEY)),
                        };
                        map.insert(key, self.nested(value, depth + 1)?);
                        Ok(())
                    });
                    result.is_ok()
                })?;
                result.map(|()| Item::from(map).into())
            }
            Kind::Other => Err(PyError::type_error(UNKNOWN)),
        }
    }

    /// An item of a list. A sequence cannot hold a sequence, so a list
    /// in a list is an array.
    fn member(&mut self, v: &ExiPyVal, depth: usize) -> PyResult<Sequence> {
        if depth > MAX_NESTING {
            return Err(PyError::value_error(TOO_DEEP));
        }
        let list = match v.tag {
            ExiPyValTag::PyObj => HostRef::from_val(v),
            _ => None,
        };
        if let Some(list) = list {
            if let Kind::List = inspect(&list)? {
                let members =
                    map_list(&list, |item| self.member(item, depth + 1))?;
                return Ok(Item::from(XdmArray::from_members(members)).into());
            }
        }
        self.nested(v, depth)
    }

    /// A value that C has already taken apart.
    fn item(&mut self, v: &ExiPyVal) -> PyResult<Sequence> {
        let atomic = match v.tag {
            ExiPyValTag::None | ExiPyValTag::Unset => {
                return Ok(Sequence::empty());
            }
            ExiPyValTag::Bool => Atomic::boolean(v.int_val != 0),
            ExiPyValTag::Int => Atomic::integer(v.int_val as i64),
            ExiPyValTag::Str => {
                Atomic::string(v.text(c"the text is not UTF-8")?)
            }
            ExiPyValTag::Bytes => {
                Atomic::Base64Binary(v.as_bytes().unwrap_or(&[]).into())
            }
            _ => {
                let node =
                    DomNodeHandle::arg(v, &dom::Node::TYPE_DEF, UNKNOWN)?;
                return Ok(self.node(node).into());
            }
        };
        Ok(atomic.into())
    }

    /// The names and values of a `variables` or `params` argument.
    pub fn variables(
        &mut self,
        arg: &ExiPyVal,
        msg: &'static CStr,
    ) -> PyResult<Vec<(OwnedName, Sequence)>> {
        let mut out = Vec::new();
        super::each_name(arg, msg, |name, value| {
            out.push((super::name(name)?, self.value(value)?));
            Ok(())
        })?;
        Ok(out)
    }

    /// The `documents` given as text.
    pub fn texts(&self) -> Rc<dyn TextResolver> {
        Rc::new(Texts(self.texts.clone()))
    }

    /// Calls `f` with the documents. They cannot change until it
    /// returns.
    pub fn with_docs<R>(
        &self,
        f: impl FnOnce(&DocSet<'_, 'static>) -> R,
    ) -> R {
        let handles: Vec<_> = self
            .docs
            .iter()
            .map(|doc| DomNodeHandle {
                doc: doc.clone(),
                node: self.spare.node,
            })
            .collect();
        let trees: Vec<_> = handles.iter().map(DomNodeHandle::tree).collect();
        let spare = self.spare.tree();
        // Dropped before the string pools that it borrows.
        let mut docs = DocSet::new();
        for tree in &trees {
            docs.add(tree);
        }
        if trees.is_empty() {
            docs = docs.with_strings(spare.strings());
        }
        f(&docs)
    }
}

const UNKNOWN: &CStr = c"expected a Node, str, bytes, bool, int, float, Decimal, list, tuple, dict or None";
const TOO_DEEP: &CStr = c"the value nests too deep";
const KEY: &CStr = c"a dict key must be one plain value";

/// Python writes `inf` and `nan`, which Rust reads too.
fn float(text: &str) -> exege::Result<f64> {
    text.parse().map_err(|_| Error::new(ErrorCode::Forg0001, "not a float"))
}

struct Texts(BTreeMap<String, String>);

impl TextResolver for Texts {
    fn text(&self, uri: &str, _: Option<&str>) -> exege::Result<String> {
        self.0.get(uri).cloned().ok_or_else(|| {
            let msg = uri.to_string() + " is not in documents";
            Error::new(ErrorCode::Fout1170, msg)
        })
    }
}

/// The `max_items` argument: `None` is no limit.
pub fn max_items(arg: &ExiPyVal) -> PyResult<usize> {
    let msg = c"max_items must be an int that is not negative, or None";
    match arg.set() {
        None => Ok(MAX_ITEMS),
        Some(arg) => arg.given().map_or(Ok(usize::MAX), |n| {
            usize::try_from(n.integer(msg)?)
                .map_err(|_| PyError::value_error(msg))
        }),
    }
}

/// What `evaluate()` takes, for XPath and XQuery.
pub struct Evaluation {
    pub inputs: Inputs,
    item: Option<Item>,
    variables: Vec<(OwnedName, Sequence)>,
    max_items: usize,
}

impl Evaluation {
    pub fn new(
        [context, variables, documents, limit]: &[ExiPyVal; 4],
    ) -> PyResult<Self> {
        let mut inputs = Inputs::new()?;
        let item = inputs.value(context)?;
        if item.len() > 1 {
            return Err(PyError::type_error(c"context must be one item"));
        }
        let msg = c"variables must be a dict of names and values";
        let variables = inputs.variables(variables, msg)?;
        inputs.documents(documents)?;
        Ok(Self {
            item: item.first().cloned(),
            variables,
            max_items: max_items(limit)?,
            inputs,
        })
    }

    /// Calls `f` with the context the arguments describe.
    pub fn run<R>(
        &self,
        statics: &StaticContext,
        f: impl FnOnce(&DynamicContext<'_, 'static>) -> R,
    ) -> R {
        self.inputs.with_docs(|docs| {
            let mut ctx = DynamicContext::new(docs.clone())
                .with_static(statics.clone())
                .with_text_resolver(self.inputs.texts())
                .with_max_call_depth(MAX_CALLS)
                .with_max_sequence_len(self.max_items);
            if let Some(item) = &self.item {
                ctx = ctx.with_context_item(item.clone());
            }
            for (name, value) in &self.variables {
                ctx.bind_var(name.clone(), value.clone());
            }
            with_stack(|| f(&ctx))
        })
    }
}
