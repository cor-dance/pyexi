//! XDM values as Python objects.

use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use exege::xdm::{Atomic, DocId, DocSet, Item, Node, Sequence, TreeView};
use exege::{Error, ErrorCode, Result};
use exi::dom::{Document, NodeId, NodeKind};

use crate::dom::inner::{DomDocInner, DomNodeHandle};
use crate::sax::host::{dict, list, new_tuple2};
use crate::value::{ExiPyVal, ExiPyValTag, PyResult};

use super::input::Inputs;

/// A result that no longer needs the query's documents. It becomes
/// Python objects after those are free to change again.
pub enum Out {
    Bool(bool),
    Number(ExiPyValTag, String),
    Text(String),
    Bytes(Vec<u8>),
    Node(DomNodeHandle),
    Pair(Option<String>, String),
    List(Vec<Out>),
    Dict(Vec<(Out, Out)>),
    Nothing,
}

impl Out {
    pub fn into_py(self) -> PyResult {
        Ok(match self {
            Out::Bool(b) => b.into(),
            Out::Number(tag, text) => ExiPyVal::number(tag, text),
            Out::Text(s) => s.into(),
            Out::Bytes(b) => ExiPyVal::bytes(b),
            Out::Node(node) => node.into_object(),
            Out::Pair(a, b) => new_tuple2(a.into(), b.into())?.into(),
            Out::List(items) => {
                let items: PyResult<Vec<_>> =
                    items.into_iter().map(Out::into_py).collect();
                list(&items?)?
            }
            Out::Dict(entries) => {
                let entries: PyResult<Vec<_>> = entries
                    .into_iter()
                    .map(|(k, v)| Ok((k.into_py()?, v.into_py()?)))
                    .collect();
                dict(entries?)?.into()
            }
            Out::Nothing => ExiPyVal::NONE,
        })
    }
}

/// Takes results out of the documents of one evaluation.
pub struct Exporter<'a, 'd> {
    inputs: &'a Inputs,
    docs: &'a DocSet<'d, 'static>,
    copies: Vec<(DocId, Copied)>,
}

/// The copy of a document that a query built. It has the same relations
/// between nodes, so results from one tree stay in one tree.
struct Copied {
    root: DomNodeHandle,
    nodes: BTreeMap<NodeId, NodeId>,
}

fn internal(msg: &'static str) -> Error {
    Error::new(ErrorCode::Exi, msg)
}

impl<'a, 'd> Exporter<'a, 'd> {
    pub fn new(inputs: &'a Inputs, docs: &'a DocSet<'d, 'static>) -> Self {
        Self { inputs, docs, copies: Vec::new() }
    }

    pub fn sequence(&mut self, seq: &Sequence) -> Result<Vec<Out>> {
        seq.iter().map(|item| self.item(item)).collect()
    }

    /// A value inside a map, an array or a JNode: `None`, the item, or
    /// a list.
    fn value(&mut self, seq: &Sequence) -> Result<Out> {
        let mut items = self.sequence(seq)?;
        Ok(match items.len() {
            0 => Out::Nothing,
            1 => items.remove(0),
            _ => Out::List(items),
        })
    }

    fn item(&mut self, item: &Item) -> Result<Out> {
        Ok(match item {
            Item::Atomic(a) => atomic(a),
            Item::Node(Node::Dom { doc, id }) => {
                Out::Node(self.node(*doc, *id)?)
            }
            Item::Node(Node::Namespace(ns)) => {
                Out::Pair(ns.prefix().map(String::from), ns.uri().into())
            }
            Item::Array(array) => Out::List(
                array
                    .members()
                    .iter()
                    .map(|member| self.value(member))
                    .collect::<Result<_>>()?,
            ),
            Item::Map(map) => {
                check_keys(map.entries().iter().map(|(key, _)| key))?;
                Out::Dict(
                    map.entries()
                        .iter()
                        .map(|(k, v)| Ok((atomic(k), self.value(v)?)))
                        .collect::<Result<_>>()?,
                )
            }
            Item::JNode(node) => self.value(node.value())?,
            Item::Function(_) => {
                return Err(Error::new(
                    ErrorCode::Foty0013,
                    "the result holds a function, which Python cannot call",
                ));
            }
        })
    }

    pub fn node(&mut self, doc: DocId, id: NodeId) -> Result<DomNodeHandle> {
        if let Some(own) = self.inputs.docs.get(doc.0 as usize) {
            return Ok(DomNodeHandle { doc: own.clone(), node: id });
        }
        let view = self.docs.get(doc).ok_or(internal("unknown document"))?;
        let at = match self.copies.iter().position(|(d, _)| *d == doc) {
            Some(at) => at,
            None => {
                let root =
                    DomDocInner::build(|strings| Ok(Document::new(strings)))?;
                let nodes = BTreeMap::new();
                self.copies.push((doc, Copied { root, nodes }));
                self.copies.len() - 1
            }
        };
        self.copies[at].1.node(&view, id)
    }
}

impl Copied {
    fn node(
        &mut self,
        view: &TreeView<'_, 'static>,
        id: NodeId,
    ) -> Result<DomNodeHandle> {
        if !self.nodes.contains_key(&id) {
            let mut top = id;
            while let Some(parent) = view.parent(top) {
                top = parent;
            }
            self.copy(view, top)?;
        }
        let node =
            *self.nodes.get(&id).ok_or(internal("a node was not copied"))?;
        Ok(DomNodeHandle { doc: Rc::clone(&self.root.doc), node })
    }

    /// Copies the tree at `top`, a document or a node without a parent.
    fn copy(
        &mut self,
        view: &TreeView<'_, 'static>,
        top: NodeId,
    ) -> Result<()> {
        let from = view.document();
        let mut to = self.root.tree_mut();
        if from.kind(top) != NodeKind::Document {
            let copy = to.import(from, top, true)?;
            return pair(&mut self.nodes, from, top, &to, copy);
        }
        // `exege` keeps the children of a document it builds in an
        // element, which its own view of the tree leaves out.
        let holder =
            from.root().filter(|root| !view.children(top).contains(root));
        // A doctype is not a node in XDM, and `import` does not take
        // it.
        let children: Vec<_> = from
            .children(holder.unwrap_or(top))
            .filter(|child| from.kind(*child) != NodeKind::Doctype)
            .collect();
        // Checked first, so that no later call finds half a copy.
        let count = |kind| {
            children.iter().filter(|child| from.kind(**child) == kind).count()
        };
        if count(NodeKind::Text) > 0 || count(NodeKind::Element) > 1 {
            return Err(internal(
                "the result is a document with text or several elements at \
                 the top, which a DOM document cannot hold",
            ));
        }
        let document = to.document_node();
        self.nodes.insert(top, document);
        for child in children {
            let copy = to.import(from, child, true)?;
            to.append_child(document, copy)?;
            pair(&mut self.nodes, from, child, &to, copy)?;
        }
        Ok(())
    }
}

/// Records which node each node below `a` was copied to.
fn pair(
    nodes: &mut BTreeMap<NodeId, NodeId>,
    from: &Document<'static>,
    a: NodeId,
    to: &Document<'static>,
    b: NodeId,
) -> Result<()> {
    let mut open = alloc::vec![(a, b)];
    while let Some((a, b)) = open.pop() {
        nodes.insert(a, b);
        let mut below = |a: Vec<NodeId>, b: Vec<NodeId>| {
            if a.len() != b.len() {
                return Err(internal("the copy of a tree differs from it"));
            }
            open.extend(a.into_iter().zip(b));
            Ok(())
        };
        if from.kind(a) == NodeKind::Element {
            below(from.attributes(a).collect(), to.attributes(b).collect())?;
        }
        if from.kind(a) != NodeKind::Attribute {
            below(from.children(a).collect(), to.children(b).collect())?;
        }
    }
    Ok(())
}

fn atomic(a: &Atomic) -> Out {
    // Rust writes the shortest text that reads back as the same float.
    let float =
        |x: f64| Out::Number(ExiPyValTag::Float, alloc::format!("{x}"));
    match a {
        Atomic::Boolean(b) => Out::Bool(*b),
        Atomic::Integer(i) => {
            Out::Number(ExiPyValTag::BigInt, alloc::format!("{i}"))
        }
        Atomic::Decimal(d) => {
            Out::Number(ExiPyValTag::Decimal, d.to_xpath_string())
        }
        Atomic::Float(x) => float(f64::from(*x)),
        Atomic::Double(x) => float(*x),
        Atomic::Base64Binary(b) | Atomic::HexBinary(b) => {
            Out::Bytes(b.to_vec())
        }
        Atomic::QName(name) => {
            let name = name.as_name();
            let uri = Some(name.uri()).filter(|uri| !uri.is_empty());
            Out::Pair(uri.map(String::from), name.local_name().into())
        }
        _ => Out::Text(a.to_xpath_string()),
    }
}

/// Refuses a map that would lose an entry: `true()` and `1` are two
/// keys in XPath, and `True` and `1` are one in Python.
fn check_keys<'k>(keys: impl Iterator<Item = &'k Atomic>) -> Result<()> {
    let (mut bools, mut numbers) = ([false; 2], [false; 2]);
    for key in keys {
        match key {
            Atomic::Boolean(b) => bools[usize::from(*b)] = true,
            _ if key.atomic_type().is_numeric() => {
                let x = key.to_f64()?;
                numbers[0] |= x == 0.0;
                numbers[1] |= x == 1.0;
            }
            _ => {}
        }
    }
    match (0..2).any(|i| bools[i] && numbers[i]) {
        true => Err(Error::new(
            ErrorCode::Foty0013,
            "the map has a boolean and a number that are one key in a dict",
        )),
        false => Ok(()),
    }
}
