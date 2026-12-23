use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::CStr;

use exi::dom::NodeKind;

use crate::ffi::{ExiPyMethodDef, ExiPyPropDef, ExiPyTypeDef};
use crate::value::{ExiPyVal, PyResult};

use super::inner::{DomNodeHandle, dom_err};
use super::{DOMException, Node};

static DOC: &CStr = cr#"Text()

Represents textual content in an Element or Attr.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> t = doc.createTextNode('hello')
>>> t.data
'hello'
>>> t.appendData(' world')
>>> t.data
'hello world'
>>> str(t)
'<DOM Text node "hello world">'
"#;

static SUBSTRING_DOC: &CStr = c"substringData(offset, count)

Extract a range of characters from the text node.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> doc.createTextNode('abcdef').substringData(2, 3)
'cde'
";

static APPEND_DOC: &CStr = c"appendData(arg)

Append a string to the end of the character data.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> t = doc.createTextNode('hi')
>>> t.appendData('!')
>>> t.data
'hi!'
";

static INSERT_DOC: &CStr = c"insertData(offset, arg)

Insert a string at the specified character offset.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> t = doc.createTextNode('ac')
>>> t.insertData(1, 'b')
>>> t.data
'abc'
";

static DELETE_DOC: &CStr = c"deleteData(offset, count)

Remove a range of characters from the text node.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> t = doc.createTextNode('abcd')
>>> t.deleteData(1, 2)
>>> t.data
'ad'
";

static REPLACE_DOC: &CStr = c"replaceData(offset, count, arg)

Replace characters starting at offset with arg.

>>> import exi.dom
>>> doc = exi.dom.Document()
>>> t = doc.createTextNode('abcd')
>>> t.replaceData(1, 2, 'XYZ')
>>> t.data
'aXYZd'
";

static SPLIT_DOC: &CStr = c"splitText(offset)

Break this node into two Text nodes at offset and return the new node.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a>hello</a>')
>>> t2 = doc.documentElement.firstChild.splitText(2)
>>> (doc.documentElement.firstChild.data, t2.data)
('he', 'llo')
";

const DATA: &CStr = c"data must be str";
const INTS: &CStr = c"offset and count must be ints";

pub(super) fn data(h: &DomNodeHandle) -> String {
    h.tree().content(h.node)
}

pub(super) fn set_data(h: &DomNodeHandle, val: &ExiPyVal) -> PyResult<()> {
    Node::set_content(h, val, DATA)
}

pub(super) fn length(h: &DomNodeHandle) -> isize {
    data(h).chars().count() as isize
}

/// The text of this node and the Text nodes next to it.
fn whole_text(h: &DomNodeHandle) -> String {
    let d = h.tree();
    let is_text = |n| d.kind(n) == NodeKind::Text;
    let mut first = h.node;
    while let Some(before) = d.prev_sibling(first).filter(|&n| is_text(n)) {
        first = before;
    }
    let mut out = String::new();
    let mut next = Some(first).filter(|&n| is_text(n));
    while let Some(n) = next {
        out += &d.content(n);
        next = d.next_sibling(n).filter(|&n| is_text(n));
    }
    out
}

/// The text before, inside and after a range, or `IndexSizeErr`.
fn cut(
    h: &DomNodeHandle,
    offset: isize,
    count: isize,
) -> PyResult<[String; 3]> {
    let chars: Vec<char> = data(h).chars().collect();
    if offset < 0 || count < 0 || offset as usize > chars.len() {
        let bad = &DOMException::IndexSizeErr::TYPE_DEF;
        return Err(dom_err(bad, "index out of range"));
    }
    let start = offset as usize;
    let end = (start + count as usize).min(chars.len());
    Ok([&chars[..start], &chars[start..end], &chars[end..]]
        .map(|part| part.iter().collect()))
}

fn substring_data(
    h: &DomNodeHandle,
    [offset, count]: &[ExiPyVal; 2],
) -> PyResult<String> {
    let [_, inside, _] = cut(h, offset.integer(INTS)?, count.integer(INTS)?)?;
    Ok(inside)
}

fn append_data(h: &DomNodeHandle, [text]: &[ExiPyVal; 1]) -> PyResult<()> {
    let text = text.text(c"appendData() expected str")?;
    h.tree_mut().add_content(h.node, text)?;
    Ok(())
}

fn replace_data(
    h: &DomNodeHandle,
    [offset, count, text]: &[ExiPyVal; 3],
) -> PyResult<()> {
    let (offset, count) = (offset.integer(INTS)?, count.integer(INTS)?);
    let text = text.text(c"arg must be str")?;
    let [before, _, after] = cut(h, offset, count)?;
    h.tree_mut().set_content(h.node, &(before + text + &after))?;
    Ok(())
}

fn split_text(h: &DomNodeHandle, [offset]: &[ExiPyVal; 1]) -> PyResult {
    let offset = offset.integer(c"offset must be int")?;
    let [left, _, right] = cut(h, offset, 0)?;
    let new = {
        let mut doc = h.tree_mut();
        doc.set_content(h.node, &left)?;
        let new = doc.new_text(&right);
        if doc.parent(h.node).is_some() {
            doc.insert_after(h.node, new)?;
        }
        new
    };
    Ok(h.wrap(new))
}

static METHODS: &[ExiPyMethodDef] = methods! {
    "substringData"(2) => substring_data, SUBSTRING_DOC;
    "appendData"(1) => append_data, APPEND_DOC;
    "insertData"(2) => |h, [offset, text]| {
        replace_data(h, &[*offset, ExiPyVal::int(0), *text])
    }, INSERT_DOC;
    "deleteData"(2) => |h, [offset, count]| {
        replace_data(h, &[*offset, *count, ExiPyVal::static_str("")])
    }, DELETE_DOC;
    "replaceData"(3) => replace_data, REPLACE_DOC;
    "splitText"(1) => split_text, SPLIT_DOC;
};

static DATA_PROP_DOC: &CStr = c"Character data of the Text node.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a>one</a>')
>>> text = doc.documentElement.firstChild
>>> text.data
'one'
>>> text.data = '1 < 2'
>>> doc.toxml()
'<a>1 &lt; 2</a>'
";

static LENGTH_PROP_DOC: &CStr = c"Number of characters in the Text node.

>>> import exi.dom
>>> exi.dom.Document().createTextNode('one').length
3
";

static WHOLE_TEXT_PROP_DOC: &CStr = c"Concatenated text of all logically adjacent Text nodes.

>>> import exi.dom
>>> doc = exi.dom.parseString('<a>onetwo</a>')
>>> text = doc.documentElement.firstChild
>>> two = text.splitText(3)
>>> text.data, text.wholeText
('one', 'onetwo')
";

static PROPS: &[ExiPyPropDef] = props! {
    "data" => [data, set_data], DATA_PROP_DOC;
    "length" => [length], LENGTH_PROP_DOC;
    "wholeText" => [whole_text],
        WHOLE_TEXT_PROP_DOC;
};

/// Type descriptor for `exi.dom.Text`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(
        refuse c"use Document.createTextNode() to create Text nodes"
    ),
    methods: METHODS.as_ptr(),
    props: PROPS.as_ptr(),
    ..Node::subtype(c"Text", c"exi.dom.Text", DOC)
};
