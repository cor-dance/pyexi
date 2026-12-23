use alloc::string::String;
use core::ffi::CStr;

use exi::dom::raw::RawDtd;

use super::Node;
use super::inner::DomNodeHandle;
use crate::ffi::{ExiPyPropDef, ExiPyTypeDef};

static DOC: &CStr = c"DocumentType()

Represents the DOCTYPE declaration of a Document.

>>> import exi.dom
>>> impl = exi.dom.getDOMImplementation()
>>> dt = impl.createDocumentType('html', '-//W3C//DTD HTML', 'http://example.com')
>>> dt.name
'html'
>>> dt.publicId
'-//W3C//DTD HTML'
>>> str(dt)
'<DOM DocumentType: html>'
";

/// The public and system identifiers, `None` when empty.
pub(super) fn external_ids(h: &DomNodeHandle) -> [Option<String>; 2] {
    // SAFETY: `h` is a live Doctype node, which is a `RawDtd`; its
    // strings end with a NUL.
    let dtd = unsafe { &*h.tree().raw(h.node).cast::<RawDtd>() };
    [dtd.ExternalID, dtd.SystemID].map(|id| {
        if id.is_null() {
            return None;
        }
        let id = unsafe { CStr::from_ptr(id.cast()) }.to_str().ok()?;
        (!id.is_empty()).then(|| id.into())
    })
}

fn public_id(h: &DomNodeHandle) -> Option<String> {
    let [public, _] = external_ids(h);
    public
}

fn system_id(h: &DomNodeHandle) -> Option<String> {
    let [_, system] = external_ids(h);
    system
}

static NAME_PROP_DOC: &CStr = c"Name of the DTD.

>>> import exi.dom
>>> exi.dom.parseString('<!DOCTYPE a><a/>').doctype.name
'a'
";

static PUBLIC_ID_PROP_DOC: &CStr = cr#"Public identifier of the external subset, or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<!DOCTYPE a PUBLIC "p" "a.dtd"><a/>')
>>> doc.doctype.publicId
'p'
"#;

static SYSTEM_ID_PROP_DOC: &CStr = cr#"System identifier of the external subset, or None.

>>> import exi.dom
>>> doc = exi.dom.parseString('<!DOCTYPE a SYSTEM "a.dtd"><a/>')
>>> doc.doctype.systemId
'a.dtd'
"#;

static PROPS: &[ExiPyPropDef] = props! {
    "name" => [Node::own_name], NAME_PROP_DOC;
    "publicId" => [public_id],
        PUBLIC_ID_PROP_DOC;
    "systemId" => [system_id],
        SYSTEM_ID_PROP_DOC;
};

/// Type descriptor for `exi.dom.DocumentType`.
pub static TYPE_DEF: ExiPyTypeDef = ExiPyTypeDef {
    new_fn: constructor!(
        refuse c"use DOMImplementation.createDocumentType() to create DocumentType nodes"
    ),
    props: PROPS.as_ptr(),
    ..Node::subtype(c"DocumentType", c"exi.dom.DocumentType", DOC)
};
