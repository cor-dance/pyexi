//! The `Node` methods that change a list of children.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use exi::ErrorKind;
use exi::dom::{Document as ExiDocument, NodeId, NodeKind};

use crate::value::{ExiPyVal, PyError, PyResult};

use super::DOMException;
use super::Node::node_arg;
use super::inner::{DomNodeHandle, dom_err};

fn same_doc(h: &DomNodeHandle, other: &DomNodeHandle) -> PyResult<()> {
    h.check_same_doc(other, "node belongs to a different Document")
}

/// Refuses a node that is not a child of `h`.
fn check_child(
    h: &DomNodeHandle,
    child: &DomNodeHandle,
    msg: &str,
) -> PyResult<()> {
    if h.tree().parent(child.node) == Some(h.node) {
        return Ok(());
    }
    Err(dom_err(&DOMException::NotFoundErr::TYPE_DEF, msg))
}

/// libexi has one kind of error for a node that cannot go somewhere and
/// for a bad name. Here it is always the node.
fn misplaced(e: exi::Error) -> PyError {
    match e.kind() {
        ErrorKind::Arg => {
            let type_def = &DOMException::HierarchyRequestErr::TYPE_DEF;
            dom_err(type_def, &format!("{e}"))
        }
        _ => e.into(),
    }
}

/// Puts `node` below `parent`, before `next` or last.
fn put(
    doc: &mut ExiDocument<'static>,
    parent: NodeId,
    node: NodeId,
    next: Option<NodeId>,
) -> exi::Result<()> {
    match next {
        Some(next) => doc.insert_before(next, node),
        None => doc.append_child(parent, node),
    }
}

/// Puts `new`, or the children of a fragment, before `next` or last. If
/// one of them cannot go there, none of them does.
fn insert(
    h: &DomNodeHandle,
    new: &DomNodeHandle,
    next: Option<NodeId>,
) -> PyResult<()> {
    let is_fragment = h.is_fragment(new.node);
    let mut doc = h.tree_mut();
    if !is_fragment {
        return put(&mut doc, h.node, new.node, next).map_err(misplaced);
    }
    let mut above = Some(h.node);
    while let Some(node) = above {
        if node == new.node {
            drop(doc);
            let type_def = &DOMException::HierarchyRequestErr::TYPE_DEF;
            return Err(dom_err(type_def, "a node cannot go inside itself"));
        }
        above = doc.parent(node);
    }
    let nodes: Vec<NodeId> = doc.children(new.node).collect();
    let result =
        nodes.iter().try_for_each(|&n| put(&mut doc, h.node, n, next));
    if result.is_err() {
        // Each to the end, so they are in order again.
        for &node in &nodes {
            let _ = doc.append_child(new.node, node);
        }
    }
    drop(doc);
    result.map_err(misplaced)
}

fn append(h: &DomNodeHandle, new: &DomNodeHandle) -> PyResult<()> {
    same_doc(h, new)?;
    insert(h, new, None)
}

pub(super) fn append_child(
    h: &DomNodeHandle,
    [new]: &[ExiPyVal; 1],
) -> PyResult {
    append(h, node_arg(new, c"appendChild() expected a Node")?)?;
    Ok(*new)
}

pub(super) fn insert_before(
    h: &DomNodeHandle,
    [arg, next]: &[ExiPyVal; 2],
) -> PyResult {
    let new = node_arg(arg, c"expected Node for newChild")?;
    let Some(next) = next.given() else {
        append(h, new)?;
        return Ok(*arg);
    };
    let next = node_arg(next, c"expected Node or None for refChild")?;
    same_doc(h, new)?;
    same_doc(h, next)?;
    check_child(h, next, "refChild is not a child")?;
    insert(h, new, Some(next.node))?;
    Ok(*arg)
}

pub(super) fn remove_child(
    h: &DomNodeHandle,
    [arg]: &[ExiPyVal; 1],
) -> PyResult {
    let old = node_arg(arg, c"removeChild() expected a Node")?;
    same_doc(h, old)?;
    check_child(h, old, "oldChild is not a child")?;
    h.tree_mut().unlink(old.node);
    Ok(*arg)
}

pub(super) fn replace_child(
    h: &DomNodeHandle,
    [new, arg]: &[ExiPyVal; 2],
) -> PyResult {
    let new = node_arg(new, c"expected Node for newChild")?;
    let old = node_arg(arg, c"expected Node for oldChild")?;
    same_doc(h, new)?;
    same_doc(h, old)?;
    check_child(h, old, "oldChild is not a child")?;
    if !h.is_fragment(new.node) {
        let replaced = h.tree_mut().replace(old.node, new.node);
        replaced.map_err(misplaced)?;
        return Ok(*arg);
    }
    // The old node goes first: a document has room for one root.
    let next = h.tree().next_sibling(old.node);
    h.tree_mut().unlink(old.node);
    if let Err(e) = insert(h, new, next) {
        let _ = put(&mut h.tree_mut(), h.node, old.node, next);
        return Err(e);
    }
    Ok(*arg)
}

pub(super) fn clone_node(
    h: &DomNodeHandle,
    [deep]: &[ExiPyVal; 1],
) -> PyResult {
    let deep = deep.flag(c"deep must be a bool")?;
    let copy = h.tree_mut().copy(h.node, deep)?;
    if h.is_fragment(h.node) {
        h.doc.borrow_mut().mark_fragment(copy);
    }
    Ok(h.wrap(copy))
}

/// Merged and empty Text nodes are unlinked, not freed: Python may
/// still hold them.
pub(super) fn normalize(doc: &mut ExiDocument<'static>, node: NodeId) {
    let kids: Vec<NodeId> = doc.children(node).collect();
    let mut before: Option<(NodeId, String)> = None;
    for k in kids {
        if doc.kind(k) != NodeKind::Text {
            before = None;
            if doc.kind(k) == NodeKind::Element {
                normalize(doc, k);
            }
            continue;
        }
        let text = doc.content(k);
        if text.is_empty() {
            doc.unlink(k);
        } else if let Some((first, all)) = &mut before {
            all.push_str(&text);
            let _ = doc.set_content(*first, all);
            doc.unlink(k);
        } else {
            before = Some((k, text));
        }
    }
}
